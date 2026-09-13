use std::collections::HashMap;

use sqlx::{FromRow, Postgres, QueryBuilder};
use uuid::Uuid;

use super::{ConnectionPersistenceError, ConnectionSummaryRow, PostgresConnectionRepository};
use crate::{
    adapters::contract::{AdapterSourceAvailability, AdapterTerm},
    services::connections::{ConnectionDirectoryEntry, ConnectionSourceSummary},
};

#[derive(FromRow)]
struct ConnectionSourceSummaryRow {
    connection_id: Uuid,
    source_id: Uuid,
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
        let connections = sqlx::query_as::<_, ConnectionSummaryRow>(
            "SELECT
    id,
    provider_id,
    display_name,
    status,
    created_at,
    updated_at
FROM connections
ORDER BY created_at, id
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
                let connection = row.into_summary()?;
                Ok(ConnectionDirectoryEntry {
                    sources: sources
                        .remove(&connection.connection_id)
                        .unwrap_or_default(),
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
}
fn source_query(connection: Option<Uuid>) -> QueryBuilder<Postgres> {
    let mut query = QueryBuilder::new(
        "SELECT s.connection_id, s.id AS source_id, s.account_id, a.display_name AS account_display_name,
    s.display_name, s.kind_namespace, s.kind_name, s.availability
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
