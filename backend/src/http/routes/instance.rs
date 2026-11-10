use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State},
    routing::get,
};

use crate::{
    http::{
        error::{ApiQuery, ErrorResponse, HttpError, JsonBody},
        state::HttpState,
    },
    models::auth::User,
    services::instance::{InstanceSettings, UpdateInstanceSettings},
    storage::audit::{AuditEvent, AuditQuery},
};

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/admin/audit", get(audit_history))
        .route(
            "/api/v1/settings/instance",
            get(instance_settings).put(update_instance_settings),
        )
        .layer(DefaultBodyLimit::max(8192))
}

#[utoipa::path(
    get, path = "/api/v1/settings/instance",
    tag = "settings",
    summary = "Read instance settings",
    description = "Check active options and environment overrides.",
    responses(
        (status = 200, description = "Current instance settings.", body = InstanceSettings)
    )
)]
pub(super) async fn instance_settings(State(state): State<HttpState>) -> Json<InstanceSettings> {
    Json(state.application.instance.settings())
}

#[utoipa::path(
    put, path = "/api/v1/settings/instance",
    tag = "settings",
    summary = "Update instance settings",
    description = "Applies options immediately. Environment overrides are read-only.",
    request_body = UpdateInstanceSettings,
    responses(
        (status = 200, description = "Saved instance settings.", body = InstanceSettings),
        (status = 400, description = "The setting is invalid.", body = ErrorResponse),
        (status = 403, description = "Insufficient permissions, invalid origin or environment-managed value.", body = ErrorResponse)
    )
)]
pub(super) async fn update_instance_settings(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    JsonBody(input): JsonBody<UpdateInstanceSettings>,
) -> Result<Json<InstanceSettings>, HttpError> {
    Ok(Json(
        state
            .application
            .instance
            .update(&user.name, input, &state.application.auth)
            .await?,
    ))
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
