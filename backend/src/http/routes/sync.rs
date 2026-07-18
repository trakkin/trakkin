use std::sync::Arc;

use axum::{Json, Router, extract::State, routing::post};

use crate::{
    Application,
    error::Error,
    http::{
        dto::sync::{PlanResponse, RunResponse},
        error::ErrorResponse,
    },
    services::sync::{self, Route},
};

pub(super) fn router() -> Router<Arc<Application>> {
    Router::new()
        .route("/api/v1/sync/preview", post(preview_sync))
        .route("/api/v1/sync/runs", post(run_sync))
}

#[utoipa::path(
    post, path = "/api/v1/sync/preview",
    tag = "synchronization",
    summary = "Compare two libraries",
    request_body = Route,
    responses(
        (status = 200, description = "Changes that a run would make.", body = PlanResponse),
        (status = 404, description = "The library does not exist.", body = ErrorResponse),
        (status = 409, description = "One of the libraries has not been read yet.", body = ErrorResponse),
        (status = 422, description = "The mappings are invalid.", body = ErrorResponse),
        (status = 502, description = "The provider or its service is unavailable.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn preview_sync(
    State(application): State<Arc<Application>>,
    Json(route): Json<Route>,
) -> Result<Json<PlanResponse>, Error> {
    Ok(Json(sync::preview(&application, route).await?.into()))
}

#[utoipa::path(
    post, path = "/api/v1/sync/runs",
    tag = "synchronization",
    summary = "Apply the changes between two libraries",
    request_body = Route,
    responses(
        (status = 200, description = "Every attempted change with its error, if any.", body = RunResponse),
        (status = 404, description = "The library does not exist.", body = ErrorResponse),
        (status = 409, description = "One of the libraries has not been read yet.", body = ErrorResponse),
        (status = 422, description = "The mappings are invalid.", body = ErrorResponse),
        (status = 502, description = "The provider or its service is unavailable.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn run_sync(
    State(application): State<Arc<Application>>,
    Json(route): Json<Route>,
) -> Result<Json<RunResponse>, Error> {
    Ok(Json(sync::run(&application, route).await?.into()))
}
