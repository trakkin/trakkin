use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use uuid::Uuid;

use crate::{
    http::{
        dto::catalog::{ItemDetailResponse, PageResponse, ScanResponse, SourceResponse},
        error::{ApiPath, ApiQuery, ErrorResponse, HttpError},
        state::HttpState,
    },
    storage::catalog::Browse,
};

pub(super) fn router() -> Router<HttpState> {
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
pub(super) async fn get_source(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<SourceResponse>, HttpError> {
    Ok(Json(
        state.application.catalog.store.source(id).await?.into(),
    ))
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
        (status = 400, description = "The page size or cursor is invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn list_items(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
    ApiQuery(browse): ApiQuery<Browse>,
) -> Result<Json<PageResponse>, HttpError> {
    let page = state.application.catalog.store.browse(id, browse).await?;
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
pub(super) async fn get_item(
    State(state): State<HttpState>,
    ApiPath((id, key)): ApiPath<(Uuid, String)>,
) -> Result<Json<ItemDetailResponse>, HttpError> {
    Ok(Json(
        state.application.catalog.store.item(id, &key).await?.into(),
    ))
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
pub(super) async fn start_scan(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<(StatusCode, Json<ScanResponse>), HttpError> {
    let scan = state.application.catalog.store.queue(id).await?;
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
pub(super) async fn latest_scan(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<Option<ScanResponse>>, HttpError> {
    let scan = state.application.catalog.store.latest(id).await?;
    Ok(Json(scan.map(Into::into)))
}
