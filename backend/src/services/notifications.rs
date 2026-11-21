use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{error::ApplicationError, models::auth::User};

#[derive(Clone, Debug)]
pub struct Notice {
    pub id: String,
    pub user_id: Option<Uuid>,
    pub kind: String,
    pub severity: String,
    pub title: String,
    pub message: String,
    pub href: Option<String>,
}

#[tonic::async_trait]
pub trait Notifier: Send + Sync {
    async fn publish(&self, notice: Notice) -> Result<(), ApplicationError>;

    async fn resolve(&self, id: String) -> Result<(), ApplicationError>;
}

#[derive(Clone)]
pub struct InAppNotifier {
    pool: PgPool,
}

#[derive(Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A notice that can remain visible after the underlying issue is resolved. All times are Unix milliseconds."
)]
pub struct Notification {
    pub id: String,
    pub kind: String,
    pub severity: String,
    pub title: String,
    pub message: String,
    #[doc = "Where to inspect or act on the issue."]
    pub href: Option<String>,
    #[serde(with = "time::serde::timestamp::milliseconds")]
    #[schema(value_type = i64)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::timestamp::milliseconds")]
    #[schema(value_type = i64)]
    pub updated_at: OffsetDateTime,
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    pub read_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    pub dismissed_at: Option<OffsetDateTime>,
    #[doc = "When Trakkin detected that the issue had cleared."]
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    pub resolved_at: Option<OffsetDateTime>,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(description = "`read` keeps a notice visible. `dismiss` also removes it from the list.")]
pub enum NoticeAction {
    Read,
    Dismiss,
}

impl InAppNotifier {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[tonic::async_trait]
impl Notifier for InAppNotifier {
    async fn publish(&self, notice: Notice) -> Result<(), ApplicationError> {
        sqlx::query(
            "INSERT INTO notifications (
    id,
    user_id,
    kind,
    severity,
    title,
    message,
    href
) VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (
    id
) DO UPDATE SET
    severity
    = excluded.severity,
    title = excluded.title,
    message = excluded.message,
    href = excluded.href,
    updated_at = excluded.updated_at,
    read_at = NULL,
    dismissed_at = NULL,
    resolved_at
    = NULL WHERE (
    notifications.severity,
    notifications.title,
    notifications.message,
    notifications.href
) IS DISTINCT FROM (
    excluded.severity, excluded.title, excluded.message, excluded.href
)
OR notifications.resolved_at IS NOT NULL
",
        )
        .bind(notice.id)
        .bind(notice.user_id)
        .bind(notice.kind)
        .bind(notice.severity)
        .bind(notice.title)
        .bind(notice.message)
        .bind(notice.href)
        .execute(&self.pool)
        .await
        .map_err(|error| {
            tracing::error!(%error,"notification delivery failed");
            ApplicationError::internal("Notification could not be saved")
        })?;
        Ok(())
    }

    async fn resolve(&self, id: String) -> Result<(), ApplicationError> {
        sqlx::query(
            "UPDATE notifications SET
    resolved_at = current_timestamp, updated_at = current_timestamp
WHERE id = $1 AND resolved_at IS NULL
",
        )
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(|_| ApplicationError::internal("Notification could not be resolved"))?;
        Ok(())
    }
}

impl InAppNotifier {
    pub async fn list(&self, user: &User) -> Result<Vec<Notification>, ApplicationError> {
        sqlx::query_as(
            "SELECT
    id,
    kind,
    severity,
    title,
    message,
    href,
    created_at,
    updated_at,
    read_at,
    dismissed_at,
    resolved_at
FROM notifications
WHERE
    (user_id = $1 OR (user_id IS NULL AND $2))
    AND dismissed_at IS NULL
ORDER BY (resolved_at IS NULL) DESC, updated_at DESC, id
LIMIT 100
",
        )
        .bind(user.id)
        .bind(user.admin)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| ApplicationError::internal("Notifications are unavailable"))
    }

    pub async fn read(&self, user: &User, ids: &[String]) -> Result<(), ApplicationError> {
        sqlx::query(
            "UPDATE notifications SET read_at = current_timestamp
WHERE
    id = any($3)
    AND (user_id = $1 OR (user_id IS NULL AND $2))
    AND read_at IS NULL AND dismissed_at IS NULL
",
        )
        .bind(user.id)
        .bind(user.admin)
        .bind(ids)
        .execute(&self.pool)
        .await
        .map_err(|_| ApplicationError::internal("Notifications could not be marked as read"))?;
        Ok(())
    }

    pub async fn clear(&self, user: &User) -> Result<(), ApplicationError> {
        sqlx::query(
            "UPDATE notifications
SET
    dismissed_at = current_timestamp,
    read_at = coalesce(read_at, current_timestamp)
WHERE
    (user_id = $1 OR (user_id IS NULL AND $2))
    AND dismissed_at IS NULL
",
        )
        .bind(user.id)
        .bind(user.admin)
        .execute(&self.pool)
        .await
        .map_err(|_| ApplicationError::internal("Notifications could not be cleared"))?;
        Ok(())
    }

    pub async fn act(
        &self,
        user: &User,
        id: &str,
        action: NoticeAction,
    ) -> Result<(), ApplicationError> {
        let changed = sqlx::query(
            "UPDATE notifications
SET
    read_at
    = CASE
        WHEN $3 THEN COALESCE(read_at, CURRENT_TIMESTAMP) ELSE CURRENT_TIMESTAMP
    END,
    dismissed_at = CASE WHEN $3 THEN CURRENT_TIMESTAMP ELSE dismissed_at END
WHERE id = $4 AND (user_id = $1 OR (user_id IS NULL AND $2))",
        )
        .bind(user.id)
        .bind(user.admin)
        .bind(matches!(action, NoticeAction::Dismiss))
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(|_| ApplicationError::internal("Notification could not be updated"))?;
        if changed.rows_affected() == 0 {
            return Err(ApplicationError::new(
                crate::error::ApplicationErrorCode::InvalidRequest,
                "This notice is unavailable in your workspace",
            ));
        }
        Ok(())
    }
}
