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
    status = 'running', started_at = current_timestamp
FROM (
    SELECT connection_id FROM connection_discoveries WHERE status = 'queued'
    ORDER BY created_at, id FOR UPDATE SKIP LOCKED LIMIT 1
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
        error: Option<&str>,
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
    finished_at = current_timestamp
WHERE id = $1 AND NOT terminal RETURNING *
",
        )
        .bind(id)
        .bind(error)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(DiscoveryError::NotFound)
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
