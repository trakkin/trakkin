use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use uuid::Uuid;

use crate::{
    Application,
    error::Error,
    http::dto::catalog::{PageResponse, ScanResponse, SourceResponse},
    storage::catalog::Browse,
};

pub(super) fn router() -> Router<Arc<Application>> {
    Router::new()
        .route("/api/v1/sources/{id}", get(get_source))
        .route("/api/v1/sources/{id}/items", get(list_items))
        .route("/api/v1/sources/{id}/scans", post(start_scan))
        .route("/api/v1/sources/{id}/scans/latest", get(latest_scan))
}

async fn get_source(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<SourceResponse>, Error> {
    Ok(Json(application.catalog.store.source(id).await?.into()))
}

async fn list_items(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
    Query(browse): Query<Browse>,
) -> Result<Json<PageResponse>, Error> {
    let page = application.catalog.store.browse(id, browse).await?;
    Ok(Json(page.into()))
}

async fn start_scan(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<ScanResponse>), Error> {
    let scan = application.catalog.store.queue(id).await?;
    Ok((StatusCode::ACCEPTED, Json(scan.into())))
}

async fn latest_scan(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Option<ScanResponse>>, Error> {
    let scan = application.catalog.store.latest(id).await?;
    Ok(Json(scan.map(Into::into)))
}
