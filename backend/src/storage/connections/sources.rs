use trakkin_provider_sdk::Source as DiscoveredSource;
use uuid::Uuid;

use super::{ConnectionPersistenceError, PostgresConnectionRepository, lock_connection};
use crate::models::catalog::Source;

impl PostgresConnectionRepository {
    pub async fn list_sources(
        &self,
        connection_id: Uuid,
    ) -> Result<Vec<Source>, ConnectionPersistenceError> {
        self.require_connection(connection_id).await?;
        Ok(sqlx::query_as(
            "SELECT id, connection_id, display_name
FROM sources
WHERE connection_id = $1 AND removed_at IS NULL
ORDER BY display_name, id
",
        )
        .bind(connection_id)
        .fetch_all(&self.pool)
        .await?)
    }

    // A source that disappears keeps its row, because an unmounted drive can bring it back.
    pub async fn record_sources(
        &self,
        connection_id: Uuid,
        sources: &[DiscoveredSource],
    ) -> Result<(), ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        lock_connection(&mut transaction, connection_id).await?;
        sqlx::query(
            "UPDATE connections
SET
    status = 'ready',
    execution_revision = execution_revision + 1,
    updated_at = current_timestamp
WHERE id = $1
",
        )
        .bind(connection_id)
        .execute(&mut *transaction)
        .await?;
        let keys: Vec<_> = sources.iter().map(|source| source.key.as_str()).collect();
        sqlx::query(
            "UPDATE sources
SET removed_at = current_timestamp
WHERE connection_id = $1 AND source_key <> all($2) AND removed_at IS NULL
",
        )
        .bind(connection_id)
        .bind(&keys)
        .execute(&mut *transaction)
        .await?;
        for source in sources {
            sqlx::query(
                "INSERT INTO sources (connection_id, source_key, display_name)
VALUES ($1, $2, $3)
ON CONFLICT (connection_id, source_key) DO UPDATE SET
    display_name = excluded.display_name,
    removed_at = NULL
",
            )
            .bind(connection_id)
            .bind(&source.key)
            .bind(&source.display_name)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}
