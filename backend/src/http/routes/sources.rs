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
    http::{
        dto::catalog::{ItemDetailResponse, PageResponse, ScanResponse, SourceResponse},
        error::ErrorResponse,
    },
    storage::catalog::Browse,
};

pub(super) fn router() -> Router<Arc<Application>> {
    Router::new()
        .route("/api/v1/sources/{id}", get(get_source))
        .route("/api/v1/sources/{id}/items", get(list_items))
        .route("/api/v1/sources/{id}/items/{key}", get(get_item))
        .route("/api/v1/sources/{id}/scans", post(start_scan))
        .route("/api/v1/sources/{id}/scans/latest", get(latest_scan))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{id}",
    tag = "catalog",
    summary = "Read a library",
    params(("id" = Uuid, Path, description = "ID of the library.")),
    responses(
        (status = 200, description = "The library.", body = SourceResponse),
        (status = 404, description = "The library does not exist.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn get_source(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<SourceResponse>, Error> {
    Ok(Json(application.catalog.store.source(id).await?.into()))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{id}/items",
    tag = "catalog",
    summary = "Browse a library",
    params(("id" = Uuid, Path, description = "ID of the library."),
        Browse),
    responses(
        (status = 200, description = "A page of items in library order.", body = PageResponse),
        (status = 404, description = "The library does not exist.", body = ErrorResponse),
        (status = 422, description = "The page size or cursor is invalid.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn list_items(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
    Query(browse): Query<Browse>,
) -> Result<Json<PageResponse>, Error> {
    let page = application.catalog.store.browse(id, browse).await?;
    Ok(Json(page.into()))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{id}/items/{key}",
    tag = "catalog",
    summary = "Read an item",
    params(
        ("id" = Uuid, Path, description = "ID of the library."),
        ("key" = String, Path, description = "Key of the item.")
    ),
    responses(
        (status = 200, description = "The item and the items that contain it.", body = ItemDetailResponse),
        (status = 404, description = "The library or item does not exist.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn get_item(
    State(application): State<Arc<Application>>,
    Path((id, key)): Path<(Uuid, String)>,
) -> Result<Json<ItemDetailResponse>, Error> {
    Ok(Json(application.catalog.store.item(id, &key).await?.into()))
}

#[utoipa::path(
    post, path = "/api/v1/sources/{id}/scans",
    tag = "catalog",
    summary = "Read a library again",
    params(("id" = Uuid, Path, description = "ID of the library.")),
    responses(
        (status = 202, description = "The queued scan, or the one already in progress.", body = ScanResponse),
        (status = 404, description = "The library does not exist.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn start_scan(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<ScanResponse>), Error> {
    let scan = application.catalog.store.queue(id).await?;
    Ok((StatusCode::ACCEPTED, Json(scan.into())))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{id}/scans/latest",
    tag = "catalog",
    summary = "Read the latest scan of a library",
    params(("id" = Uuid, Path, description = "ID of the library.")),
    responses(
        (status = 200, description = "The latest scan, or null if there is none.", body = Option<ScanResponse>),
        (status = 404, description = "The library does not exist.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn latest_scan(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Option<ScanResponse>>, Error> {
    let scan = application.catalog.store.latest(id).await?;
    Ok(Json(scan.map(Into::into)))
}
