use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State},
    routing::{get, post},
};
use trakkin_web::{ApiQuery, JsonBody};

use crate::{
    http::{
        error::{HttpError, ProviderProblem},
        state::HttpState,
    },
    models::auth::User,
    services::instance::{InstanceSettings, Overview, Release, UpdateInstanceSettings},
    storage::audit::{AuditEvent, AuditQuery},
};

#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub(super) struct AuditPage {
    events: Vec<AuditEvent>,
    next_cursor: Option<i64>,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/admin/overview", get(get_server_overview))
        .route("/api/v1/admin/release", post(check_release))
        .route("/api/v1/admin/audit", get(list_audit_events))
        .route(
            "/api/v1/settings/instance",
            get(get_instance_settings).put(update_instance_settings),
        )
        .layer(DefaultBodyLimit::max(8192))
}

#[utoipa::path(
    get, path = "/api/v1/settings/instance",
    tag = "settings",
    summary = "Read instance settings",
    description = "Check active network settings, pending changes and environment overrides.",
    responses(
        (status = 200, description = "Current instance settings.", body = InstanceSettings)
    )
)]
pub(super) async fn get_instance_settings(
    State(state): State<HttpState>,
) -> Result<Json<InstanceSettings>, HttpError> {
    Ok(Json(state.application.instance.get().await?))
}

#[utoipa::path(
    put, path = "/api/v1/settings/instance",
    tag = "settings",
    summary = "Update instance settings",
    description = "Applies runtime options immediately and network settings on restart. Environment overrides are read-only.",
    request_body = UpdateInstanceSettings,
    responses(
        (status = 200, description = "Saved instance settings.", body = InstanceSettings),
        (status = 400, description = "The setting is invalid or required by OpenID Connect.", body = ProviderProblem),
        (status = 403, description = "Insufficient permissions, invalid origin or environment-managed value.", body = ProviderProblem)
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
    get, path = "/api/v1/admin/overview", tag = "settings",
    summary = "Check server health",
    description = "Returns runtime and storage information for this installation.",
    responses((status = 200, description = "Server status.", body = Overview))
)]
pub(super) async fn get_server_overview(State(state): State<HttpState>) -> Json<Overview> {
    Json(
        state
            .application
            .instance
            .overview(&state.data_directory)
            .await,
    )
}

#[utoipa::path(
    post, path = "/api/v1/admin/release", tag = "settings",
    summary = "Check for updates",
    description = "Contact GitHub for the latest public Trakkin release.",
    responses((status = 200, description = "Published release.", body = Release),
              (status = 500, description = "Release information unavailable.", body = ProviderProblem))
)]
pub(super) async fn check_release(
    State(state): State<HttpState>,
) -> Result<Json<Release>, HttpError> {
    Ok(Json(state.application.instance.check_release().await?))
}

#[utoipa::path(
    get, path = "/api/v1/admin/audit", tag = "settings",
    summary = "List administrative actions",
    description = "Lists up to 100 actions, most recent first.",
    params(("cursor" = Option<i64>, Query, description = "Return events older than this event ID."),
        ("limit" = Option<u32>, Query, description = "Number of events to return, from 1 to 100."),
        ("search" = Option<String>, Query, description = "Match actor, action, target, resource or request ID."),
        ("resource" = Option<String>, Query, description = "Filter by resource."),
        ("failed" = Option<bool>, Query, description = "Show only failures or successes.")),
    responses((status = 200, description = "Audit history.", body = AuditPage))
)]
pub(super) async fn list_audit_events(
    State(state): State<HttpState>,
    ApiQuery(query): ApiQuery<AuditQuery>,
) -> Result<Json<AuditPage>, HttpError> {
    let limit = query.limit();
    let mut events = state.application.instance.history(query).await?;
    let next_cursor = super::next_cursor(&mut events, limit, |event| event.id);
    Ok(Json(AuditPage {
        events,
        next_cursor,
    }))
}
