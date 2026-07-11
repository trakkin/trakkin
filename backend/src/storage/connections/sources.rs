use uuid::Uuid;

use super::{ConnectionPersistenceError, PostgresConnectionRepository};
use crate::models::catalog::Source;

impl PostgresConnectionRepository {
    pub async fn list_sources(
        &self,
        connection_id: Uuid,
    ) -> Result<Vec<Source>, ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM connections WHERE id = $1 FOR SHARE")
            .bind(connection_id)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or(ConnectionPersistenceError::ConnectionNotFound)?;
        let sources = sqlx::query_as(
            "SELECT id, connection_id, source_key, display_name
FROM sources
WHERE connection_id = $1 AND removed_at IS NULL
ORDER BY display_name, id
",
        )
        .bind(connection_id)
        .fetch_all(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(sources)
    }

    // A source that disappears keeps its row, because an unmounted drive can bring it back.
    pub async fn record_sources(
        &self,
        connection_id: Uuid,
        sources: &[(String, String)],
    ) -> Result<(), ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        let keys: Vec<_> = sources.iter().map(|(key, _)| key.as_str()).collect();
        sqlx::query(
            "UPDATE sources
SET removed_at = current_timestamp
WHERE connection_id = $1 AND source_key <> ALL($2) AND removed_at IS NULL
",
        )
        .bind(connection_id)
        .bind(&keys)
        .execute(&mut *transaction)
        .await?;
        for (key, display_name) in sources {
            sqlx::query(
                "INSERT INTO sources (connection_id, source_key, display_name)
VALUES ($1, $2, $3)
ON CONFLICT (connection_id, source_key) DO UPDATE SET
    display_name = excluded.display_name,
    removed_at = NULL
",
            )
            .bind(connection_id)
            .bind(key)
            .bind(display_name)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }
}
