mod health;

use sqlx::PgPool;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::{
        auth::User,
        notifications::{NewNotification, Notification, NotificationAction},
    },
};

#[derive(Clone)]
pub struct NotificationStore {
    pool: PgPool,
}

impl NotificationStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Unresolved notifications come first, then the most recently updated ones.
    pub async fn notifications(&self, user: &User) -> Result<Vec<Notification>, ApplicationError> {
        Ok(sqlx::query_as(
            r#"
SELECT
    id, kind, severity, title, message, href, created_at, updated_at,
    read_at, dismissed_at, resolved_at
FROM notifications
WHERE
    (user_id = $1 OR (user_id IS NULL AND $2))
    AND dismissed_at IS NULL
ORDER BY (resolved_at IS NULL) DESC, updated_at DESC, id
LIMIT 100
"#,
        )
        .bind(user.id)
        .bind(user.admin)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Publishes a notification, or shows it again if it says something new.
    pub async fn publish(&self, notification: NewNotification) -> Result<(), ApplicationError> {
        sqlx::query(
            r#"
INSERT INTO notifications (id, user_id, kind, severity, title, message, href)
VALUES ($1, $2, $3, $4, $5, $6, $7)
ON CONFLICT (id) DO UPDATE SET
    severity = excluded.severity,
    title = excluded.title,
    message = excluded.message,
    href = excluded.href,
    updated_at = excluded.updated_at,
    read_at = NULL,
    dismissed_at = NULL,
    resolved_at = NULL
WHERE
notifications.resolved_at IS NOT NULL
OR (
    notifications.severity, notifications.title,
    notifications.message, notifications.href
) IS DISTINCT FROM (
    excluded.severity, excluded.title, excluded.message, excluded.href
)
"#,
        )
        .bind(notification.id)
        .bind(notification.user_id)
        .bind(notification.kind)
        .bind(notification.severity)
        .bind(notification.title)
        .bind(notification.message)
        .bind(notification.href)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn resolve(&self, id: &str) -> Result<(), ApplicationError> {
        sqlx::query(
            r#"
UPDATE notifications
SET resolved_at = current_timestamp, updated_at = current_timestamp
WHERE id = $1 AND resolved_at IS NULL
"#,
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn mark_read(&self, user: &User, ids: &[String]) -> Result<(), ApplicationError> {
        sqlx::query(
            r#"
UPDATE notifications
SET read_at = current_timestamp
WHERE
    id = any($3)
    AND (user_id = $1 OR (user_id IS NULL AND $2))
    AND read_at IS NULL AND dismissed_at IS NULL
"#,
        )
        .bind(user.id)
        .bind(user.admin)
        .bind(ids)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn clear(&self, user: &User) -> Result<(), ApplicationError> {
        sqlx::query(
            r#"
UPDATE notifications
SET
    dismissed_at = current_timestamp,
    read_at = coalesce(read_at, current_timestamp)
WHERE
    (user_id = $1 OR (user_id IS NULL AND $2))
    AND dismissed_at IS NULL
"#,
        )
        .bind(user.id)
        .bind(user.admin)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn act(
        &self,
        user: &User,
        id: &str,
        action: NotificationAction,
    ) -> Result<(), ApplicationError> {
        let changed = sqlx::query(
            r#"
UPDATE notifications
SET
    read_at = CASE
        WHEN $3 THEN coalesce(read_at, current_timestamp)
        ELSE current_timestamp
    END,
    dismissed_at = CASE WHEN $3 THEN current_timestamp ELSE dismissed_at END
WHERE id = $4 AND (user_id = $1 OR (user_id IS NULL AND $2))
"#,
        )
        .bind(user.id)
        .bind(user.admin)
        .bind(matches!(action, NotificationAction::Dismiss))
        .bind(id)
        .execute(&self.pool)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(ApplicationError::new(
                ApplicationErrorCode::NotificationNotFound,
                "This notification doesn't exist any more.",
            ));
        }
        Ok(())
    }
}
