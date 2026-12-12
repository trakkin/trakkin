use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Serialize;
use trakkin_web::{LIVE_PATH, READY_PATH};

use crate::{
    http::{error::HttpError, state::HttpState},
    models::auth::User,
    services::operations::Operations,
};

#[derive(Serialize)]
pub(super) struct ReadinessSnapshot {
    ready: bool,
}

#[utoipa::path(
    get, path = "/api/v1/operations",
    tag = "operations",
    summary = "Check library health",
    description = "Use the scan and history timestamps to see how fresh each library is. A queued write \
        may be waiting for a retry or a provider rate limit.",
    responses(
        (
            status = 200,
            description = "Library status in this workspace and the current mapping revision.",
            body = Operations
        ),
    )
)]
pub(super) async fn get_operations(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
) -> Result<Json<Operations>, HttpError> {
    let mapping_revision = state
        .application
        .mappings
        .state()
        .await?
        .evaluation_revision;
    let libraries = state.application.operations.libraries(user.id).await?;
    Ok(Json(Operations {
        mapping_revision,
        libraries,
    }))
}

pub(super) fn router() -> Router<HttpState> {
    Router::new().route("/api/v1/operations", get(get_operations))
}

pub(in crate::http) fn health() -> Router<HttpState> {
    Router::new()
        .route(LIVE_PATH, get(liveness))
        .route(READY_PATH, get(readiness))
}

pub(super) async fn liveness() -> StatusCode {
    StatusCode::OK
}

pub(super) async fn readiness(State(state): State<HttpState>) -> Response {
    let ready = state.application.operations.is_ready().await;
    (
        if ready {
            StatusCode::OK
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        },
        Json(ReadinessSnapshot { ready }),
    )
        .into_response()
}
