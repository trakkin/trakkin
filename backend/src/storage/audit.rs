use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{error::ApplicationError, runtime::diagnostics::request_id};

#[derive(Serialize, sqlx::FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Administrative action, outcome and non-secret changes. Times are Unix milliseconds."
)]
pub(crate) struct AuditEvent {
    pub id: i64,
    occurred_at: i64,
    actor: String,
    action: String,
    resource: String,
    target: Option<String>,
    status: i32,
    request_id: Option<Uuid>,
    previous_value: Option<String>,
    new_value: Option<String>,
}

#[derive(Deserialize, Default)]
pub(crate) struct AuditQuery {
    cursor: Option<i64>,
    limit: Option<u32>,
    search: Option<String>,
    resource: Option<String>,
    failed: Option<bool>,
}

pub(crate) struct Event<'a> {
    pub actor: &'a str,
    pub action: &'a str,
    pub resource: &'a str,
    pub target: Option<&'a str>,
    pub status: u16,
}

impl AuditQuery {
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(100).clamp(1, 100)
    }
}

impl Event<'_> {
    pub async fn insert(
        &self,
        tx: &mut PgConnection,
        previous: Option<&str>,
        new: Option<&str>,
    ) -> Result<(), ApplicationError> {
        sqlx::query(
            r#"
INSERT INTO audit_events (
    actor,
    action,
    resource,
    target,
    status,
    request_id,
    previous_value,
    new_value
) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
"#,
        )
        .bind(self.actor)
        .bind(self.action)
        .bind(self.resource)
        .bind(self.target)
        .bind(i32::from(self.status))
        .bind(request_id())
        .bind(previous)
        .bind(new)
        .execute(tx)
        .await?;
        Ok(())
    }
}

pub(crate) async fn change(
    tx: &mut PgConnection,
    actor: &str,
    action: &str,
    target: &str,
    previous: Option<&str>,
    new: Option<&str>,
) -> Result<(), ApplicationError> {
    Event {
        actor,
        action,
        resource: "Configuration",
        target: Some(target),
        status: 200,
    }
    .insert(tx, previous, new)
    .await
}

pub(crate) async fn record(
    tx: &mut PgConnection,
    actor: &str,
    action: &str,
    target: Option<&str>,
) -> Result<(), ApplicationError> {
    Event {
        actor,
        action,
        resource: if target.is_some() {
            "Users"
        } else {
            "Authentication"
        },
        target,
        status: 204,
    }
    .insert(tx, None, None)
    .await
}

pub(crate) async fn history(
    pool: &PgPool,
    query: AuditQuery,
) -> Result<Vec<AuditEvent>, ApplicationError> {
    let limit = i64::from(query.limit()) + 1;
    sqlx::query_as(
        r#"
SELECT
    id,
    (extract(EPOCH FROM occurred_at) * 1000)::BIGINT AS occurred_at,
    actor,
    action,
    resource,
    target,
    status,
    request_id,
    previous_value,
    new_value
FROM audit_events
WHERE
    ($1::BIGINT IS NULL OR id < $1)
    AND ($2::TEXT IS NULL OR resource = $2)
    AND ($3::BOOLEAN IS NULL OR (status >= 400) = $3)
    AND (
        $4::TEXT IS NULL
        OR strpos(
            lower(concat_ws(' ', actor, action, resource, target, request_id)),
            lower($4)
        )
        > 0
    )
ORDER BY id DESC LIMIT $5
"#,
    )
    .bind(query.cursor)
    .bind(query.resource)
    .bind(query.failed)
    .bind(query.search)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(Into::into)
}

pub(crate) async fn owner(
    tx: &mut PgConnection,
    action: &str,
    target: Option<&str>,
) -> Result<(), ApplicationError> {
    let name: String = sqlx::query_scalar("SELECT name FROM app_users WHERE admin")
        .fetch_one(&mut *tx)
        .await?;
    record(tx, &name, action, target).await
}
