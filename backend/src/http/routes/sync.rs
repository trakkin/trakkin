use std::sync::Arc;

use axum::{Json, Router, extract::State, routing::post};

use crate::{
    Application,
    error::Error,
    http::dto::sync::{PlanResponse, RunResponse},
    services::sync::{self, Route},
};

pub(super) fn router() -> Router<Arc<Application>> {
    Router::new()
        .route("/api/v1/sync/preview", post(preview_sync))
        .route("/api/v1/sync/runs", post(run_sync))
}

async fn preview_sync(
    State(application): State<Arc<Application>>,
    Json(route): Json<Route>,
) -> Result<Json<PlanResponse>, Error> {
    Ok(Json(sync::preview(&application, route).await?.into()))
}

async fn run_sync(
    State(application): State<Arc<Application>>,
    Json(route): Json<Route>,
) -> Result<Json<RunResponse>, Error> {
    Ok(Json(sync::run(&application, route).await?.into()))
}
