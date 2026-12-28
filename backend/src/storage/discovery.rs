use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::{ApplicationError, ApplicationErrorCode, IntoApplicationError};

#[derive(Clone, Debug, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The latest background discovery job for a connection. Its timestamps are Unix milliseconds."
)]
pub struct ConnectionDiscovery {
    pub id: Uuid,
    pub connection_id: Uuid,
    pub status: String,
    #[doc = "When true, no more status updates are expected for this job."]
    pub terminal: bool,
    #[doc = "A cancellation request can precede the final status."]
    pub cancel_requested: bool,
    pub error: Option<String>,
    #[serde(with = "time::serde::timestamp::milliseconds")]
    #[schema(value_type = i64)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    pub started_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    pub finished_at: Option<OffsetDateTime>,
    #[doc = "Next automatic connection attempt, in Unix milliseconds."]
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    pub retry_at: Option<OffsetDateTime>,
    #[serde(skip)]
    #[schema(ignore)]
    pub request_id: Option<Uuid>,
}

#[derive(Clone)]
pub struct ConnectionDiscoveryStore {
    pool: PgPool,
}

#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    #[error("source discovery database operation failed: {0}")]
    Database(#[from] sqlx::Error),
    #[error("connection was not found")]
    ConnectionNotFound,
    #[error("source discovery was not found")]
    NotFound,
}

impl ConnectionDiscoveryStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn enqueue(
        &self,
        user_id: Uuid,
        connection: Uuid,
        id: Uuid,
        request_id: Option<Uuid>,
    ) -> Result<ConnectionDiscovery, DiscoveryError> {
        let mut tx = self.pool.begin().await?;
        let exists = sqlx::query_scalar::<_, Uuid>(
            "SELECT id
FROM connections
WHERE id = $1 AND user_id = $2
FOR UPDATE
",
        )
        .bind(connection)
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await?;
        if exists.is_none() {
            return Err(DiscoveryError::ConnectionNotFound);
        }
        let job = sqlx::query_as(
            "INSERT INTO connection_discoveries (
    connection_id, id, request_id, status
)
VALUES ($1, $2, $3, 'queued')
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
",
        )
        .bind(connection)
        .bind(id)
        .bind(request_id)
        .fetch_optional(&mut *tx)
        .await?;
        let job = match job {
            Some(job) => job,
            None => {
                sqlx::query_as(
                    "SELECT * FROM connection_discoveries WHERE connection_id = $1
",
                )
                .bind(connection)
                .fetch_one(&mut *tx)
                .await?
            }
        };
        tx.commit().await?;
        Ok(job)
    }

    pub async fn get_for_user(
        &self,
        user_id: Uuid,
        connection: Uuid,
    ) -> Result<Option<ConnectionDiscovery>, DiscoveryError> {
        if !super::connections::owns_connection(&self.pool, user_id, connection).await? {
            return Err(DiscoveryError::ConnectionNotFound);
        }
        self.get(connection).await
    }

    pub(crate) async fn get(
        &self,
        connection: Uuid,
    ) -> Result<Option<ConnectionDiscovery>, DiscoveryError> {
        Ok(sqlx::query_as(
            "SELECT * FROM connection_discoveries WHERE connection_id = $1
",
        )
        .bind(connection)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn claim(&self) -> Result<Option<ConnectionDiscovery>, DiscoveryError> {
        Ok(sqlx::query_as(
            "UPDATE connection_discoveries discovery SET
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
    FOR UPDATE OF d SKIP LOCKED LIMIT 1
) next
WHERE discovery.connection_id = next.connection_id RETURNING discovery.*
",
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn cancel(
        &self,
        user_id: Uuid,
        connection: Uuid,
        id: Uuid,
    ) -> Result<ConnectionDiscovery, DiscoveryError> {
        sqlx::query_as(
            "UPDATE connection_discoveries SET
    cancel_requested = CASE WHEN terminal THEN cancel_requested ELSE TRUE END,
    finished_at
    = CASE WHEN status = 'queued' THEN current_timestamp ELSE finished_at END,
    status
    = CASE
        WHEN status = 'queued' THEN 'cancelled' WHEN
            status = 'running'
            THEN 'cancelling'
        ELSE status
    END
WHERE
    connection_id = $1 AND id = $2
    AND EXISTS (
        SELECT 1
        FROM connections
        WHERE id = $1 AND user_id = $3
    )
RETURNING *
",
        )
        .bind(connection)
        .bind(id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DiscoveryError::NotFound)
    }

    pub async fn finish(
        &self,
        id: Uuid,
        error: Option<&ApplicationError>,
    ) -> Result<ConnectionDiscovery, DiscoveryError> {
        sqlx::query_as(
            "UPDATE connection_discoveries SET
    status
    = CASE
        WHEN cancel_requested THEN 'cancelled' WHEN
            $2::text IS NULL
            THEN 'succeeded'
        ELSE 'failed'
    END,
    error = CASE WHEN cancel_requested THEN NULL ELSE $2 END,
    retry_at
    = CASE WHEN NOT cancel_requested THEN background_retry_at(retries, $3) END,
    finished_at = current_timestamp
WHERE id = $1 AND NOT terminal RETURNING *
",
        )
        .bind(id)
        .bind(error.map(|error| &error.message))
        .bind(error.and_then(ApplicationError::background_retry_seconds))
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DiscoveryError::NotFound)
    }

    pub async fn provider_exited(&self, connection: Uuid) -> Result<bool, DiscoveryError> {
        let mut tx = self.pool.begin().await?;
        let changed = sqlx::query(
            "UPDATE connections SET status = 'unavailable', updated_at = current_timestamp
WHERE id = $1 AND status = 'ready'",
        )
        .bind(connection)
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() == 0 {
            return Ok(false);
        }
        let scheduled = sqlx::query(
            "UPDATE connection_discoveries SET
    id = gen_random_uuid(),
    status = 'failed',
    error = 'The provider stopped unexpectedly.',
    retries
    = CASE
        WHEN
            finished_at < current_timestamp - interval '5 minutes'
            THEN 0
        ELSE retries
    END,
    retry_at = background_retry_at(
        CASE
            WHEN
                finished_at < current_timestamp - interval '5 minutes'
                THEN 0
            ELSE retries
        END,
        0
    ),
    created_at = current_timestamp,
    started_at = NULL,
    finished_at = current_timestamp,
    request_id = NULL
WHERE connection_id = $1 AND status = 'succeeded'",
        )
        .bind(connection)
        .execute(&mut *tx)
        .await?;
        if scheduled.rows_affected() == 0 {
            return Ok(false);
        }
        tx.commit().await?;
        Ok(true)
    }

    pub async fn recover(&self) -> Result<(), DiscoveryError> {
        sqlx::query(
            "UPDATE connection_discoveries SET
    status = CASE WHEN cancel_requested THEN 'cancelled' ELSE 'queued' END,
    started_at = NULL,
    finished_at = CASE WHEN cancel_requested THEN current_timestamp END
WHERE status IN ('running', 'cancelling')
",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

impl IntoApplicationError for DiscoveryError {
    fn into_application_error(self) -> ApplicationError {
        match self {
            Self::ConnectionNotFound => ApplicationError::new(
                ApplicationErrorCode::ConnectionNotFound,
                "connection was not found",
            ),
            Self::NotFound => ApplicationError::new(
                ApplicationErrorCode::DiscoveryNotFound,
                "source discovery was not found",
            ),
            Self::Database(_) => ApplicationError::new(
                ApplicationErrorCode::Internal,
                "source discovery could not be updated",
            ),
        }
    }
}
