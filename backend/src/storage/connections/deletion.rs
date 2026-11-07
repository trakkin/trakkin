use sqlx::{FromRow, PgExecutor};
use uuid::Uuid;

use super::{
    ConnectionPersistenceError, PostgresConnectionRepository, secrets::clear_connection_secrets,
};
use crate::services::connections::{
    BeginConnectionDeletion, ConnectionDeletionImpact, FinishConnectionDeletion,
};

#[derive(FromRow)]
struct ConnectionDeletionImpactRow {
    connection_id: Uuid,
    source_count: i64,
    discovery_count: i64,
    active_discovery_count: i64,
    authentication_session_count: i64,
}

impl PostgresConnectionRepository {
    pub async fn connection_deletion_impact(
        &self,
        connection_id: Uuid,
    ) -> Result<ConnectionDeletionImpact, ConnectionPersistenceError> {
        deletion_impact(&self.pool, connection_id).await
    }

    pub async fn begin_connection_deletion(
        &self,
        command: BeginConnectionDeletion,
    ) -> Result<ConnectionDeletionImpact, ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        let exists = sqlx::query_scalar::<_, Uuid>(
            "SELECT id
FROM connections
WHERE id = $1
FOR UPDATE
",
        )
        .bind(command.connection_id)
        .fetch_optional(&mut *transaction)
        .await?;
        if exists.is_none() {
            return Err(ConnectionPersistenceError::ConnectionNotFound);
        }
        let impact = deletion_impact(&mut *transaction, command.connection_id).await?;
        if impact.active_discovery_count > 0 {
            return Err(ConnectionPersistenceError::ConnectionBusy);
        }
        let libraries = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM sources WHERE connection_id = $1 FOR UPDATE",
        )
        .bind(command.connection_id)
        .fetch_all(&mut *transaction)
        .await?;
        if command.forget
            && sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(
    SELECT 1 FROM sync_writes
    WHERE
        source_id = ANY($1) AND attempts > 0
        AND status IN ('uncertain', 'dispatching', 'reading_back')
)",
            )
            .bind(&libraries)
            .fetch_one(&mut *transaction)
            .await?
        {
            return Err(ConnectionPersistenceError::ConnectionBusy);
        }
        suspend(&mut transaction, &libraries, true).await?;
        sqlx::query("UPDATE sources SET included = false WHERE connection_id = $1")
            .bind(command.connection_id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query(
            "UPDATE connections
SET
    status = 'disabled',
    updated_at = $1,
    execution_revision = execution_revision + 1
WHERE id = $2
",
        )
        .bind(command.disabled_at)
        .bind(command.connection_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(impact)
    }

    pub async fn finish_connection_deletion(
        &self,
        command: FinishConnectionDeletion,
    ) -> Result<(), ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        let status = sqlx::query_scalar::<_, String>(
            "SELECT status
FROM connections
WHERE id = $1
FOR UPDATE
",
        )
        .bind(command.connection_id)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(ConnectionPersistenceError::ConnectionNotFound)?;
        if status != "disabled" {
            return Err(ConnectionPersistenceError::DeletionNotFenced);
        }
        clear_connection_secrets(&mut transaction, command.connection_id).await?;
        if command.forget {
            sqlx::query(
                "DELETE FROM sync_policies WHERE id IN (
    SELECT p.policy_id FROM sync_policy_sources p
    JOIN sources s ON s.id = p.source_id WHERE s.connection_id = $1
)",
            )
            .bind(command.connection_id)
            .execute(&mut *transaction)
            .await?;
            sqlx::query("DELETE FROM connections WHERE id = $1 AND status = 'disabled'")
                .bind(command.connection_id)
                .execute(&mut *transaction)
                .await?;
        } else {
            sqlx::query("DELETE FROM authentication_sessions WHERE connection_id = $1")
                .bind(command.connection_id)
                .execute(&mut *transaction)
                .await?;
            sqlx::query(
                "UPDATE connections SET status = 'pending', callback_key = gen_random_uuid()
WHERE id = $1",
            )
            .bind(command.connection_id)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}

pub(super) async fn suspend(
    tx: &mut sqlx::PgConnection,
    libraries: &[Uuid],
    confirmed: bool,
) -> Result<(), ConnectionPersistenceError> {
    if libraries.is_empty() {
        return Ok(());
    }
    let policies: Vec<(Uuid, String, bool)> = sqlx::query_as(
        r#"
SELECT id, name, enabled FROM sync_policies
WHERE
    id IN (SELECT policy_id FROM sync_policy_sources WHERE source_id = any($1))
ORDER BY id FOR UPDATE
"#,
    )
    .bind(libraries)
    .fetch_all(&mut *tx)
    .await?;
    let names = policies
        .iter()
        .filter(|p| p.2)
        .map(|p| p.1.clone())
        .collect::<Vec<_>>();
    if !confirmed && !names.is_empty() {
        return Err(ConnectionPersistenceError::SynchronizationImpactConfirmation(names));
    }
    let ids = policies.iter().map(|p| p.0).collect::<Vec<_>>();
    sqlx::query(
        r#"
UPDATE sync_policies SET
    enabled = false, revision = revision + 1,
    next_run_at = null, pending_at = null, pending_trigger = null
WHERE id = any($1) AND enabled
"#,
    )
    .bind(&ids)
    .execute(&mut *tx)
    .await?;
    let runs = sqlx::query_scalar::<_, Uuid>(
        r#"
UPDATE sync_runs SET
    status = 'failed', planning_lease = NULL, planning_until = NULL
WHERE
    status IN ('queued', 'planning', 'applying', 'awaiting_review', 'previewed')
    AND (policy_id = any($1) OR id IN (
        SELECT run_id FROM sync_writes WHERE source_id = any($2)
    ))
RETURNING id
"#,
    )
    .bind(&ids)
    .bind(libraries)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query(
        r#"
UPDATE sync_writes SET
    status = CASE WHEN attempts > 0 THEN 'uncertain' ELSE 'blocked' END,
    error = 'Library disconnected or deselected', delivery_lease = NULL
WHERE run_id = any($1) AND status IN (
    'queued', 'review', 'dispatching', 'reading_back'
)
"#,
    )
    .bind(runs)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        r#"
UPDATE catalog_scans SET
    status = 'failed', finished_at = current_timestamp,
    error = 'Library disconnected or deselected'
WHERE source_id = any($1) AND status IN ('queued', 'running')
"#,
    )
    .bind(libraries)
    .execute(tx)
    .await?;
    Ok(())
}

impl ConnectionDeletionImpactRow {
    fn into_impact(self) -> ConnectionDeletionImpact {
        ConnectionDeletionImpact {
            connection_id: self.connection_id,
            source_count: self.source_count,
            discovery_count: self.discovery_count,
            active_discovery_count: self.active_discovery_count,
            authentication_session_count: self.authentication_session_count,
        }
    }
}

async fn deletion_impact<'e>(
    executor: impl PgExecutor<'e>,
    connection_id: Uuid,
) -> Result<ConnectionDeletionImpact, ConnectionPersistenceError> {
    sqlx::query_as::<_, ConnectionDeletionImpactRow>(
        "SELECT
    connections.id AS connection_id,
    (
        SELECT COUNT(*)
        FROM sources
        WHERE connection_id = connections.id
    ) AS source_count,
    (
        SELECT COUNT(*)
        FROM connection_discoveries
        WHERE connection_id = connections.id
    ) AS discovery_count,
    (
        SELECT COUNT(*) FROM connection_discoveries
        WHERE
            connection_id = connections.id
            AND status IN ('queued', 'running', 'cancelling')
    ) AS active_discovery_count,
    (
        SELECT COUNT(*) FROM authentication_sessions
        WHERE connection_id = connections.id
    ) AS authentication_session_count
FROM connections
WHERE connections.id = $1
",
    )
    .bind(connection_id)
    .fetch_optional(executor)
    .await?
    .map(ConnectionDeletionImpactRow::into_impact)
    .ok_or(ConnectionPersistenceError::ConnectionNotFound)
}
