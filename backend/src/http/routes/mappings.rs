use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use uuid::Uuid;

use crate::{
    Application,
    error::Error,
    http::{
        dto::mappings::{AddMappingSourceRequest, MappingSourceResponse},
        error::ErrorResponse,
    },
};

pub(super) fn router() -> Router<Arc<Application>> {
    Router::new()
        .route(
            "/api/v1/mappings/sources",
            get(list_mapping_sources).post(add_mapping_source),
        )
        .route(
            "/api/v1/mappings/sources/{id}",
            delete(remove_mapping_source),
        )
        .route(
            "/api/v1/mappings/sources/{id}/check",
            post(check_mapping_source),
        )
}

#[utoipa::path(
    get, path = "/api/v1/mappings/sources",
    tag = "mappings",
    summary = "List mapping sources",
    responses(
        (status = 200, description = "Mapping sources, oldest first.", body = Vec<MappingSourceResponse>)
    )
)]
pub(in crate::http) async fn list_mapping_sources(
    State(application): State<Arc<Application>>,
) -> Result<Json<Vec<MappingSourceResponse>>, Error> {
    let sources = application.mappings.store.sources().await?;
    Ok(Json(sources.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    post, path = "/api/v1/mappings/sources",
    tag = "mappings",
    summary = "Add a mapping source",
    request_body = AddMappingSourceRequest,
    responses(
        (status = 201, description = "The source was saved and will be checked.", body = MappingSourceResponse),
        (status = 409, description = "The repository and branch are already a source.", body = ErrorResponse),
        (status = 422, description = "The name, repository or branch is not valid.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn add_mapping_source(
    State(application): State<Arc<Application>>,
    Json(request): Json<AddMappingSourceRequest>,
) -> Result<(StatusCode, Json<MappingSourceResponse>), Error> {
    let source = application
        .mappings
        .add_source(&request.display_name, &request.repository, &request.branch)
        .await?;
    Ok((StatusCode::CREATED, Json(source.into())))
}

#[utoipa::path(
    delete, path = "/api/v1/mappings/sources/{id}",
    tag = "mappings",
    summary = "Remove a mapping source",
    params(("id" = Uuid, Path, description = "ID of the mapping source.")),
    responses(
        (status = 204, description = "Runs no longer use its mappings."),
        (status = 404, description = "The mapping source does not exist.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn remove_mapping_source(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    application.mappings.remove_source(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/mappings/sources/{id}/check",
    tag = "mappings",
    summary = "Look for new mappings",
    params(("id" = Uuid, Path, description = "ID of the mapping source.")),
    responses(
        (status = 202, description = "The source is checked next."),
        (status = 404, description = "The mapping source does not exist.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn check_mapping_source(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    application.mappings.check_source(id).await?;
    Ok(StatusCode::ACCEPTED)
}
