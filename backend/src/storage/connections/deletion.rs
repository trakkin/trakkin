use sqlx::{FromRow, PgConnection, PgExecutor};
use uuid::Uuid;

use super::{ConnectionError, ConnectionStore, clear_connection_secrets};
use crate::models::connections::{ConnectionDeletionImpact, ConnectionStatus};

#[derive(FromRow)]
struct AffectedPolicy {
    id: Uuid,
    name: String,
    enabled: bool,
}

impl ConnectionStore {
    pub async fn deletion_impact(
        &self,
        connection_id: Uuid,
    ) -> Result<ConnectionDeletionImpact, ConnectionError> {
        deletion_impact(&self.pool, connection_id).await
    }

    /// Stops everything that uses the connection, so that its provider can be stopped as well.
    pub async fn begin_deletion(
        &self,
        connection_id: Uuid,
        forget: bool,
    ) -> Result<ConnectionDeletionImpact, ConnectionError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT id FROM connections WHERE id = $1 FOR UPDATE")
            .bind(connection_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ConnectionError::NotFound)?;
        let impact = deletion_impact(&mut *tx, connection_id).await?;
        if impact.active_discovery_count > 0 {
            return Err(ConnectionError::Busy);
        }
        let libraries: Vec<Uuid> =
            sqlx::query_scalar("SELECT id FROM sources WHERE connection_id = $1 FOR UPDATE")
                .bind(connection_id)
                .fetch_all(&mut *tx)
                .await?;
        if forget && has_unconfirmed_writes(&mut tx, &libraries).await? {
            return Err(ConnectionError::Busy);
        }
        suspend(&mut tx, &libraries, true).await?;
        sqlx::query("UPDATE sources SET included = FALSE WHERE connection_id = $1")
            .bind(connection_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            r#"
UPDATE connections
SET
    status = 'disabled',
    execution_revision = execution_revision + 1,
    updated_at = current_timestamp
WHERE id = $1
"#,
        )
        .bind(connection_id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(impact)
    }

    /// Deletes the credentials, and with `forget` also the libraries and their history.
    pub async fn finish_deletion(
        &self,
        connection_id: Uuid,
        forget: bool,
    ) -> Result<(), ConnectionError> {
        let mut tx = self.pool.begin().await?;
        let status: ConnectionStatus =
            sqlx::query_scalar("SELECT status FROM connections WHERE id = $1 FOR UPDATE")
                .bind(connection_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(ConnectionError::NotFound)?;
        if status != ConnectionStatus::Disabled {
            return Err(ConnectionError::DeletionNotStarted);
        }
        clear_connection_secrets(&mut tx, connection_id).await?;
        if forget {
            sqlx::query(
                r#"
DELETE FROM sync_policies WHERE id IN (
    SELECT p.policy_id FROM sync_policy_sources p
    JOIN sources s ON s.id = p.source_id
    WHERE s.connection_id = $1
)
"#,
            )
            .bind(connection_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM connections WHERE id = $1")
                .bind(connection_id)
                .execute(&mut *tx)
                .await?;
        } else {
            sqlx::query("DELETE FROM authentication_sessions WHERE connection_id = $1")
                .bind(connection_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                r#"
UPDATE connections SET status = 'pending', callback_key = gen_random_uuid()
WHERE id = $1
"#,
            )
            .bind(connection_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Ends the policies, runs, writes and scans of libraries that leave Trakkin.
pub(super) async fn suspend(
    tx: &mut PgConnection,
    libraries: &[Uuid],
    confirmed: bool,
) -> Result<(), ConnectionError> {
    if libraries.is_empty() {
        return Ok(());
    }
    let policies: Vec<AffectedPolicy> = sqlx::query_as(
        r#"
SELECT id, name, enabled FROM sync_policies
WHERE
    id IN (SELECT policy_id FROM sync_policy_sources WHERE source_id = any($1))
ORDER BY id
FOR UPDATE
"#,
    )
    .bind(libraries)
    .fetch_all(&mut *tx)
    .await?;
    let enabled = policies
        .iter()
        .filter(|policy| policy.enabled)
        .map(|policy| policy.name.clone())
        .collect::<Vec<_>>();
    if !confirmed && !enabled.is_empty() {
        return Err(ConnectionError::SyncImpact(enabled));
    }
    let policy_ids = policies.iter().map(|policy| policy.id).collect::<Vec<_>>();
    sqlx::query(
        r#"
UPDATE sync_policies
SET
    enabled = FALSE, revision = revision + 1,
    pending_at = NULL, pending_trigger = NULL
WHERE id = any($1) AND enabled
"#,
    )
    .bind(&policy_ids)
    .execute(&mut *tx)
    .await?;
    let runs: Vec<Uuid> = sqlx::query_scalar(
        r#"
UPDATE sync_runs
SET status = 'failed', planning_lease = NULL, planning_until = NULL
WHERE
    status IN ('queued', 'planning', 'applying', 'awaiting_review', 'previewed')
    AND (policy_id = any($1) OR id IN (
        SELECT run_id FROM sync_writes WHERE source_id = any($2)
    ))
RETURNING id
"#,
    )
    .bind(&policy_ids)
    .bind(libraries)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query(
        r#"
UPDATE sync_writes
SET
    status = CASE WHEN attempts > 0 THEN 'uncertain' ELSE 'blocked' END,
    error = 'The library was disconnected or deselected.', delivery_lease = NULL
WHERE
    run_id = any($1)
    AND status IN ('queued', 'review', 'dispatching', 'reading_back')
"#,
    )
    .bind(runs)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        r#"
UPDATE catalog_scans
SET
    status = 'failed', finished_at = current_timestamp,
    error = 'The library was disconnected or deselected.'
WHERE source_id = any($1) AND status IN ('queued', 'running')
"#,
    )
    .bind(libraries)
    .execute(tx)
    .await?;
    Ok(())
}

async fn has_unconfirmed_writes(
    tx: &mut PgConnection,
    libraries: &[Uuid],
) -> Result<bool, ConnectionError> {
    Ok(sqlx::query_scalar(
        r#"
SELECT EXISTS(
    SELECT 1 FROM sync_writes
    WHERE
        source_id = ANY($1) AND attempts > 0
        AND status IN ('uncertain', 'dispatching', 'reading_back')
)
"#,
    )
    .bind(libraries)
    .fetch_one(tx)
    .await?)
}

async fn deletion_impact(
    executor: impl PgExecutor<'_>,
    connection_id: Uuid,
) -> Result<ConnectionDeletionImpact, ConnectionError> {
    sqlx::query_as(
        r#"
SELECT
    c.id AS connection_id,
    (
        SELECT count(*) FROM sources
        WHERE connection_id = c.id
    ) AS library_count,
    (
        SELECT count(*) FROM connection_discoveries
        WHERE connection_id = c.id
    ) AS discovery_count,
    (
        SELECT count(*) FROM connection_discoveries
        WHERE
            connection_id = c.id
            AND status IN ('queued', 'running', 'cancelling')
    ) AS active_discovery_count,
    (
        SELECT count(*) FROM authentication_sessions
        WHERE connection_id = c.id
    ) AS authentication_session_count
FROM connections c
WHERE c.id = $1
"#,
    )
    .bind(connection_id)
    .fetch_optional(executor)
    .await?
    .ok_or(ConnectionError::NotFound)
}
