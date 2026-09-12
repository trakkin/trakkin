use trakkin_provider_sdk::control::model::SourceSnapshot;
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
        sources: &[SourceSnapshot],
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
        let (namespaces, values): (Vec<_>, Vec<_>) = sources
            .iter()
            .map(|source| (source.key.namespace.as_str(), source.key.value.as_str()))
            .unzip();
        sqlx::query(
            "UPDATE sources
SET removed_at = current_timestamp
WHERE
    connection_id = $1
    AND (provider_key_namespace, provider_key_value) NOT IN (
        SELECT namespace, value
        FROM unnest($2::text[], $3::text[]) AS found (namespace, value)
    )
    AND removed_at IS NULL
",
        )
        .bind(connection_id)
        .bind(&namespaces)
        .bind(&values)
        .execute(&mut *transaction)
        .await?;
        for source in sources {
            sqlx::query(
                "INSERT INTO sources (
    connection_id, provider_key_namespace, provider_key_value, display_name
)
VALUES ($1, $2, $3, $4)
ON CONFLICT (connection_id, provider_key_namespace, provider_key_value)
DO UPDATE SET
    display_name = excluded.display_name,
    removed_at = NULL
",
            )
            .bind(connection_id)
            .bind(&source.key.namespace)
            .bind(&source.key.value)
            .bind(&source.display_name)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}
