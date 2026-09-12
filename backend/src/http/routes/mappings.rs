use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{delete, get, post},
};
use uuid::Uuid;

use crate::http::{
    dto::mappings::{AddMappingSourceRequest, MappingSourceResponse},
    error::{ApiPath, ErrorResponse, HttpError, JsonBody},
    state::HttpState,
};

pub(super) fn router() -> Router<HttpState> {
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
pub(super) async fn list_mapping_sources(
    State(state): State<HttpState>,
) -> Result<Json<Vec<MappingSourceResponse>>, HttpError> {
    let sources = state.application.mappings.store.sources().await?;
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
pub(super) async fn add_mapping_source(
    State(state): State<HttpState>,
    JsonBody(request): JsonBody<AddMappingSourceRequest>,
) -> Result<(StatusCode, Json<MappingSourceResponse>), HttpError> {
    let source = state
        .application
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
pub(super) async fn remove_mapping_source(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, HttpError> {
    state.application.mappings.remove_source(id).await?;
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
pub(super) async fn check_mapping_source(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, HttpError> {
    state.application.mappings.store.request_check(id).await?;
    Ok(StatusCode::ACCEPTED)
}
