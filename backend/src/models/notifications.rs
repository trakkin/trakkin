use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

/// A notice that can remain visible after the underlying issue is resolved. All times are Unix milliseconds.
#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Notification {
    pub id: String,
    pub kind: String,
    pub severity: String,
    pub title: String,
    pub message: String,
    /// Where to inspect or act on the issue.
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
    /// When Trakkin detected that the issue had cleared.
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    pub resolved_at: Option<OffsetDateTime>,
}

/// `read` keeps a notice visible. `dismiss` also removes it from the list.
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NotificationAction {
    Read,
    Dismiss,
}

/// A notification to publish. One without a user is for the administrator.
#[derive(Clone, Debug, FromRow)]
pub struct NewNotification {
    pub id: String,
    pub user_id: Option<Uuid>,
    pub kind: String,
    pub severity: String,
    pub title: String,
    pub message: String,
    pub href: Option<String>,
}
