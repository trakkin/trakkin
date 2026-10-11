use std::collections::{HashMap, HashSet};

use sqlx::{FromRow, Postgres, QueryBuilder};
use uuid::Uuid;

use super::{
    ConnectionPersistenceError, ConnectionSummaryRow, PostgresConnectionRepository, lock_connection,
};
use crate::{
    adapters::contract::{AdapterSourceAvailability, AdapterTerm},
    models::providers::ProviderDisplay,
    services::connections::{ConnectionDirectoryEntry, ConnectionSourceSummary},
};

#[derive(FromRow)]
struct ConnectionDirectoryRow {
    #[sqlx(flatten)]
    connection: ConnectionSummaryRow,
    #[sqlx(json(nullable))]
    metadata: Option<ProviderDisplay>,
}

#[derive(FromRow)]
struct ConnectionSourceSummaryRow {
    connection_id: Uuid,
    source_id: Uuid,
    included: bool,
    account_id: Uuid,
    account_display_name: String,
    display_name: String,
    kind_namespace: String,
    kind_name: String,
    availability: String,
}

impl PostgresConnectionRepository {
    pub async fn directory(
        &self,
    ) -> Result<Vec<ConnectionDirectoryEntry>, ConnectionPersistenceError> {
        let mut transaction = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .await?;
        let connections = sqlx::query_as::<_, ConnectionDirectoryRow>(
            "SELECT
    c.id,
    c.provider_id,
    c.display_name,
    c.status,
    c.created_at,
    c.updated_at,
    p.metadata
FROM connections c LEFT JOIN providers p ON p.provider_id = c.provider_id
ORDER BY c.created_at, c.id
",
        )
        .fetch_all(&mut *transaction)
        .await?;
        let rows = source_query(None)
            .build_query_as::<ConnectionSourceSummaryRow>()
            .fetch_all(&mut *transaction)
            .await?;
        transaction.commit().await?;
        let mut sources = HashMap::<_, Vec<_>>::new();
        for row in rows {
            sources
                .entry(row.connection_id)
                .or_default()
                .push(row.into_summary()?);
        }
        connections
            .into_iter()
            .map(|row| {
                let connection = row.connection.into_summary()?;
                Ok(ConnectionDirectoryEntry {
                    sources: sources
                        .remove(&connection.connection_id)
                        .unwrap_or_default(),
                    provider_name: row.metadata.and_then(|metadata| metadata.name),
                    connection,
                })
            })
            .collect()
    }

    pub async fn list_connection_sources(
        &self,
        connection_id: Uuid,
    ) -> Result<Vec<ConnectionSourceSummary>, ConnectionPersistenceError> {
        let exists = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(
    SELECT 1 FROM connections
    WHERE id = $1
)
",
        )
        .bind(connection_id)
        .fetch_one(&self.pool)
        .await?;
        if !exists {
            return Err(ConnectionPersistenceError::ConnectionNotFound);
        }
        source_query(Some(connection_id))
            .build_query_as::<ConnectionSourceSummaryRow>()
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(ConnectionSourceSummaryRow::into_summary)
            .collect()
    }

    pub async fn select_connection_sources(
        &self,
        connection_id: Uuid,
        source_ids: Vec<Uuid>,
        confirm_synchronization_impact: bool,
    ) -> Result<(), ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        lock_connection(&mut transaction, connection_id).await?;
        let active: bool = sqlx::query_scalar(
            "SELECT EXISTS(
    SELECT 1 FROM connection_discoveries
    WHERE connection_id = $1 AND status IN ('running', 'cancelling')

)
",
        )
        .bind(connection_id)
        .fetch_one(&mut *transaction)
        .await?;
        if active {
            return Err(ConnectionPersistenceError::ConnectionBusy);
        }
        let available_ids: HashSet<Uuid> = sqlx::query_scalar(
            "SELECT id FROM sources
WHERE connection_id = $1 AND removed_at IS NULL
FOR UPDATE
",
        )
        .bind(connection_id)
        .fetch_all(&mut *transaction)
        .await?
        .into_iter()
        .collect();
        let selected: HashSet<_> = source_ids.iter().copied().collect();
        if selected.len() != source_ids.len() || !selected.is_subset(&available_ids) {
            return Err(ConnectionPersistenceError::InvalidSourceSelection);
        }
        let removed = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM sources
WHERE connection_id = $1 AND included AND NOT (id = any($2))",
        )
        .bind(connection_id)
        .bind(&source_ids)
        .fetch_all(&mut *transaction)
        .await?;
        suspend(&mut transaction, &removed, confirm_synchronization_impact).await?;
        let changed = sqlx::query(
            "UPDATE sources SET included = (id = ANY($2))
WHERE
    connection_id = $1
    AND removed_at IS NULL
    AND included IS DISTINCT FROM (id = ANY($2))
",
        )
        .bind(connection_id)
        .bind(source_ids)
        .execute(&mut *transaction)
        .await?;
        if changed.rows_affected() > 0 {
            sqlx::query(
                "UPDATE connections SET
    updated_at = CLOCK_TIMESTAMP(), execution_revision = execution_revision + 1
WHERE id = $1
",
            )
            .bind(connection_id)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}

async fn suspend(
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
    error = 'Library deselected', delivery_lease = NULL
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
    error = 'Library deselected'
WHERE source_id = any($1) AND status IN ('queued', 'running')
"#,
    )
    .bind(libraries)
    .execute(tx)
    .await?;
    Ok(())
}
fn source_query(connection: Option<Uuid>) -> QueryBuilder<Postgres> {
    let mut query = QueryBuilder::new(
        "SELECT s.connection_id, s.id AS source_id, s.account_id, a.display_name AS account_display_name,
    s.display_name, s.kind_namespace, s.kind_name, s.availability, s.included
FROM sources s
JOIN accounts a ON a.id = s.account_id
WHERE s.removed_at IS NULL AND a.removed_at IS NULL",
    );
    if let Some(id) = connection {
        query.push(" AND s.connection_id = ").push_bind(id);
    }
    query.push(" ORDER BY s.connection_id, a.display_name, s.display_name, s.id");
    query
}

impl ConnectionSourceSummaryRow {
    fn into_summary(self) -> Result<ConnectionSourceSummary, ConnectionPersistenceError> {
        Ok(ConnectionSourceSummary {
            source_id: self.source_id,
            included: self.included,
            account_id: self.account_id,
            account_display_name: self.account_display_name,
            display_name: self.display_name,
            kind: AdapterTerm {
                namespace: self.kind_namespace,
                name: self.kind_name,
            },
            availability: parse_source_availability(&self.availability)?,
        })
    }
}

fn parse_source_availability(
    availability: &str,
) -> Result<AdapterSourceAvailability, ConnectionPersistenceError> {
    match availability {
        "available" => Ok(AdapterSourceAvailability::Available),
        "unavailable" => Ok(AdapterSourceAvailability::Unavailable),
        "removed" => Ok(AdapterSourceAvailability::Removed),
        _ => Err(ConnectionPersistenceError::InvalidConnection),
    }
}
