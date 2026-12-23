use std::collections::{HashMap, HashSet};

use serde_json::Value;
use sqlx::{FromRow, Postgres, QueryBuilder};
use uuid::Uuid;

use super::{
    ConnectionPersistenceError, ConnectionSummaryRow, PostgresConnectionRepository,
    lock_active_connection,
};
use crate::{
    adapters::contract::{AdapterSourceAvailability, AdapterTerm},
    models::providers::ProviderDisplay,
    services::connections::{ConnectionDirectoryEntry, ConnectionSourceSummary},
};

enum SourceScope {
    Connection(Uuid),
    User(Uuid),
}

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
    artwork: Value,
    connection_artwork: Value,
    source_id: Uuid,
    included: bool,
    account_id: Uuid,
    account_display_name: String,
    display_name: String,
    kind_namespace: String,
    kind_name: String,
    availability: String,
    capability_revision: i64,
}

impl PostgresConnectionRepository {
    pub async fn directory(
        &self,
        user_id: Uuid,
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
    c.user_id,
    i.metadata
FROM connections c
LEFT JOIN providers p ON p.provider_id = c.provider_id
LEFT JOIN provider_installations i ON i.artifact_id = p.artifact_id
WHERE c.user_id = $1
ORDER BY c.created_at, c.id
",
        )
        .bind(user_id)
        .fetch_all(&mut *transaction)
        .await?;
        let rows = source_query(SourceScope::User(user_id))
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
        source_query(SourceScope::Connection(connection_id))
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
        lock_active_connection(&mut transaction, connection_id).await?;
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
        super::deletion::suspend(&mut transaction, &removed, confirm_synchronization_impact)
            .await?;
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

fn source_query(scope: SourceScope) -> QueryBuilder<Postgres> {
    let mut query = QueryBuilder::new(
        "SELECT s.connection_id, s.id AS source_id, s.account_id, a.display_name AS account_display_name,
    s.display_name, s.kind_namespace, s.kind_name, s.availability, s.included,
    s.capability_revision, s.artwork, c.artwork AS connection_artwork
FROM sources s
JOIN accounts a ON a.id = s.account_id
JOIN connections c ON c.id = s.connection_id
WHERE s.removed_at IS NULL AND a.removed_at IS NULL AND ",
    );
    match scope {
        SourceScope::Connection(id) => query.push("s.connection_id = ").push_bind(id),
        SourceScope::User(id) => query.push("c.user_id = ").push_bind(id),
    };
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
            capability_revision: self.capability_revision,
            artwork: serde_json::from_value(self.artwork)
                .map_err(|_| ConnectionPersistenceError::InvalidSettingValue)?,
            connection_artwork: serde_json::from_value(self.connection_artwork)
                .map_err(|_| ConnectionPersistenceError::InvalidSettingValue)?,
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
