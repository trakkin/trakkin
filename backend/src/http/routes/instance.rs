use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    routing::{get, post},
};

use crate::{
    http::{
        error::{ApiQuery, ErrorResponse, HttpError, JsonBody},
        state::HttpState,
    },
    models::auth::User,
    runtime::backup::BackupRun,
    services::instance::{InstanceSettings, Overview, Release, UpdateInstanceSettings},
    storage::audit::{AuditEvent, AuditQuery},
};

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/admin/overview", get(server_overview))
        .route("/api/v1/admin/release", post(latest_release))
        .route(
            "/api/v1/admin/backups",
            get(list_backups).post(start_backup),
        )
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
    description = "Check active network settings, pending changes and environment overrides.",
    responses(
        (status = 200, description = "Current instance settings.", body = InstanceSettings)
    )
)]
pub(super) async fn instance_settings(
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
        (status = 400, description = "The setting is invalid or required by OpenID Connect.", body = ErrorResponse),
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
            .update(
                &user.name,
                input,
                &state.application.auth,
                &state.data_directory,
            )
            .await?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/admin/overview", tag = "settings",
    summary = "Check server health",
    description = "Returns runtime and storage information for this installation.",
    responses((status = 200, description = "Server status.", body = Overview))
)]
pub(super) async fn server_overview(State(state): State<HttpState>) -> Json<Overview> {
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
              (status = 500, description = "Release information unavailable.", body = ErrorResponse))
)]
pub(super) async fn latest_release(
    State(state): State<HttpState>,
) -> Result<Json<Release>, HttpError> {
    Ok(Json(state.application.instance.check_release().await?))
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

#[utoipa::path(
    get, path = "/api/v1/admin/backups", tag = "settings",
    summary = "View backup history",
    description = "Lists the last 100 embedded database backups, including failures and retention status.",
    responses((status = 200, description = "Backup history.", body = [BackupRun]))
)]
pub(super) async fn list_backups(
    State(state): State<HttpState>,
) -> Result<Json<Vec<BackupRun>>, HttpError> {
    Ok(Json(state.application.instance.backups().await?))
}

#[utoipa::path(
    post, path = "/api/v1/admin/backups", tag = "settings",
    summary = "Back up now",
    description = "Start an online backup of the managed embedded database and application files.",
    responses((status = 202, description = "Backup queued."), (status = 400, description = "Backup unavailable or already running.", body = ErrorResponse))
)]
pub(super) async fn start_backup(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
) -> Result<StatusCode, HttpError> {
    state.application.instance.queue_backup(&user.name).await?;
    Ok(StatusCode::ACCEPTED)
}
