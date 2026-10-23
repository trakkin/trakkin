use axum::{Json, Router, extract::State, routing::get};

use crate::{
    http::{
        error::{ApiQuery, HttpError},
        state::HttpState,
    },
    storage::audit::{AuditEvent, AuditQuery},
};

pub(super) fn router() -> Router<HttpState> {
    Router::new().route("/api/v1/admin/audit", get(audit_history))
}

#[utoipa::path(
    get, path = "/api/v1/admin/audit", tag = "settings",
    summary = "List administrative actions",
    description = "Lists up to 100 actions, most recent first.",
    params(("before" = Option<i64>, Query, description = "Return events older than this event ID."),
        ("limit" = Option<i64>, Query, description = "Number of events to return, from 1 to 100."),
        ("search" = Option<String>, Query, description = "Match actor, action, target, resource or request ID."),
        ("resource" = Option<String>, Query, description = "Filter by resource."),
        ("failed" = Option<bool>, Query, description = "Show only failures or successes.")),
    responses((status = 200, description = "Audit history.", body = [AuditEvent]))
)]
pub(super) async fn audit_history(
    State(state): State<HttpState>,
    ApiQuery(query): ApiQuery<AuditQuery>,
) -> Result<Json<Vec<AuditEvent>>, HttpError> {
    Ok(Json(state.application.instance.history(query).await?))
}
