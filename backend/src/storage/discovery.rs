use sqlx::PgPool;
use uuid::Uuid;

use super::connections::{ConnectionError, require_ownership};
use crate::{error::ApplicationError, models::connections::ConnectionDiscovery};

#[derive(Clone)]
pub struct DiscoveryStore {
    pool: PgPool,
}

impl DiscoveryStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub(crate) async fn latest(
        &self,
        connection_id: Uuid,
    ) -> Result<Option<ConnectionDiscovery>, ConnectionError> {
        Ok(
            sqlx::query_as("SELECT * FROM connection_discoveries WHERE connection_id = $1")
                .bind(connection_id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn latest_for_user(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
    ) -> Result<Option<ConnectionDiscovery>, ConnectionError> {
        let mut connection = self.pool.acquire().await?;
        require_ownership(&mut connection, user_id, connection_id).await?;
        drop(connection);
        self.latest(connection_id).await
    }

    /// Queues a discovery, or returns the one that hasn't finished yet.
    pub async fn queue(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        request_id: Option<Uuid>,
    ) -> Result<ConnectionDiscovery, ConnectionError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT id FROM connections WHERE id = $1 AND user_id = $2 FOR UPDATE")
            .bind(connection_id)
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ConnectionError::NotFound)?;
        let queued = sqlx::query_as(
            r#"
INSERT INTO connection_discoveries (connection_id, id, request_id, status)
VALUES ($1, gen_random_uuid(), $2, 'queued')
ON CONFLICT (connection_id) DO UPDATE
    SET
        id = excluded.id,
        status = 'queued',
        cancel_requested = FALSE,
        error = NULL,
        retry_at = NULL,
        retries = 0,
        created_at = excluded.created_at,
        started_at = NULL,
        finished_at = NULL,
        request_id = excluded.request_id
    WHERE connection_discoveries.terminal
RETURNING *
"#,
        )
        .bind(connection_id)
        .bind(request_id)
        .fetch_optional(&mut *tx)
        .await?;
        let discovery = match queued {
            Some(discovery) => discovery,
            None => {
                sqlx::query_as("SELECT * FROM connection_discoveries WHERE connection_id = $1")
                    .bind(connection_id)
                    .fetch_one(&mut *tx)
                    .await?
            }
        };
        tx.commit().await?;
        Ok(discovery)
    }

    /// Claims the next queued discovery, or a reconnect that is due and has no open sign-in.
    pub async fn claim_next(&self) -> Result<Option<ConnectionDiscovery>, ConnectionError> {
        Ok(sqlx::query_as(
            r#"
UPDATE connection_discoveries discovery
SET
    status = 'running', started_at = current_timestamp,
    id = CASE WHEN retry_at IS NULL THEN id ELSE gen_random_uuid() END,
    created_at = coalesce(retry_at, created_at),
    retries = retries + (retry_at IS NOT NULL)::integer,
    retry_at = NULL, finished_at = NULL, error = NULL
FROM (
    SELECT d.connection_id FROM connection_discoveries d
    JOIN connections c ON c.id = d.connection_id
    WHERE
        d.status = 'queued' OR (
            d.retry_at <= current_timestamp AND c.status = 'unavailable'
            AND NOT EXISTS (
                SELECT 1 FROM authentication_sessions a
                WHERE
                    a.connection_id = c.id
                    AND a.status IN ('waiting', 'input_required')
                    AND a.expires_at > current_timestamp
            )
        )
    ORDER BY coalesce(d.retry_at, d.created_at), d.id
    LIMIT 1
    FOR UPDATE OF d SKIP LOCKED
) next
WHERE discovery.connection_id = next.connection_id
RETURNING discovery.*
"#,
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn cancel(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        discovery_id: Uuid,
    ) -> Result<ConnectionDiscovery, ConnectionError> {
        sqlx::query_as(
            r#"
UPDATE connection_discoveries
SET
    cancel_requested = cancel_requested OR NOT terminal,
    finished_at = CASE
        WHEN status = 'queued' THEN current_timestamp
        ELSE finished_at
    END,
    status = CASE status
        WHEN 'queued' THEN 'cancelled'
        WHEN 'running' THEN 'cancelling'
        ELSE status
    END
WHERE
    connection_id = $1 AND id = $2
    AND EXISTS (SELECT 1 FROM connections WHERE id = $1 AND user_id = $3)
RETURNING *
"#,
        )
        .bind(connection_id)
        .bind(discovery_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ConnectionError::DiscoveryReplaced)
    }

    pub async fn finish(
        &self,
        discovery_id: Uuid,
        error: Option<&ApplicationError>,
    ) -> Result<ConnectionDiscovery, ConnectionError> {
        sqlx::query_as(
            r#"
UPDATE connection_discoveries
SET
    status = CASE
        WHEN cancel_requested THEN 'cancelled'
        WHEN $2::text IS NULL THEN 'succeeded'
        ELSE 'failed'
    END,
    error = CASE WHEN NOT cancel_requested THEN $2 END,
    retry_at = CASE
        WHEN NOT cancel_requested THEN background_retry_at(retries, $3)
    END,
    finished_at = current_timestamp
WHERE id = $1 AND NOT terminal
RETURNING *
"#,
        )
        .bind(discovery_id)
        .bind(error.map(|error| &error.message))
        .bind(error.and_then(ApplicationError::background_retry_seconds))
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ConnectionError::DiscoveryReplaced)
    }

    /// Schedules a reconnect after the provider of a ready connection stopped on its own.
    pub async fn queue_reconnect(&self, connection_id: Uuid) -> Result<bool, ConnectionError> {
        let mut tx = self.pool.begin().await?;
        let disconnected = sqlx::query(
            r#"
UPDATE connections
SET status = 'unavailable', updated_at = current_timestamp
WHERE id = $1 AND status = 'ready'
"#,
        )
        .bind(connection_id)
        .execute(&mut *tx)
        .await?;
        if disconnected.rows_affected() == 0 {
            return Ok(false);
        }
        let scheduled = sqlx::query(
            r#"
UPDATE connection_discoveries discovery
SET
    id = gen_random_uuid(),
    status = 'failed',
    error = 'The provider stopped unexpectedly.',
    retries = recent.retries,
    retry_at = background_retry_at(recent.retries, 0),
    created_at = current_timestamp,
    started_at = NULL,
    finished_at = current_timestamp,
    request_id = NULL
FROM (
    SELECT
        connection_id,
        CASE
            WHEN finished_at < current_timestamp - interval '5 minutes' THEN 0
            ELSE retries
        END AS retries
    FROM connection_discoveries
    WHERE connection_id = $1 AND status = 'succeeded'
    FOR UPDATE
) recent
WHERE discovery.connection_id = recent.connection_id
"#,
        )
        .bind(connection_id)
        .execute(&mut *tx)
        .await?;
        if scheduled.rows_affected() == 0 {
            return Ok(false);
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Queues the discoveries again that a restart interrupted.
    pub async fn requeue_interrupted(&self) -> Result<(), ConnectionError> {
        sqlx::query(
            r#"
UPDATE connection_discoveries
SET
    status = CASE WHEN cancel_requested THEN 'cancelled' ELSE 'queued' END,
    started_at = NULL,
    finished_at = CASE WHEN cancel_requested THEN current_timestamp END
WHERE status IN ('running', 'cancelling')
"#,
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
