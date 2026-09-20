use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    routing::{delete, get, post},
};

use crate::http::{
    dto::mappings::{AddMappingSourceRequest, MappingSourceResponse},
    error::{ErrorResponse, HttpError},
    state::HttpState,
};

type JsonBody<T> = Result<Json<T>, JsonRejection>;

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/mappings/sources",
            get(list_mapping_sources).post(add_mapping_source),
        )
        .route(
            "/api/v1/mappings/sources/{source_id}",
            delete(remove_mapping_source),
        )
        .route(
            "/api/v1/mappings/sources/{source_id}/check",
            post(check_mapping_source),
        )
}

fn invalid_body(_: JsonRejection) -> HttpError {
    HttpError::invalid_request("mapping request body is invalid")
}

#[utoipa::path(
    get, path = "/api/v1/mappings/sources",
    tag = "mappings",
    summary = "List mapping sources",
    description = "Older sources take precedence over newer ones. The file `mappings.trk` in the data \
        directory comes before all of them. A source keeps the mappings of its last valid \
        revision when a check fails.",
    responses(
        (status = 200, description = "Git sources, oldest first.", body = Vec<MappingSourceResponse>),
        (status = 500, description = "Trakkin could not read the stored mappings.", body = ErrorResponse)
    )
)]
pub(super) async fn list_mapping_sources(
    State(state): State<HttpState>,
) -> Result<Json<Vec<MappingSourceResponse>>, HttpError> {
    let sources = state.application.mappings.sources().await?;
    Ok(Json(sources.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    post, path = "/api/v1/mappings/sources",
    tag = "mappings",
    summary = "Add a Git mapping source",
    description = "Trakkin checks the branch at once and then every hour.",
    request_body = AddMappingSourceRequest,
    responses(
        (
            status = 201,
            description = "The source was saved and will be checked.",
            body = MappingSourceResponse
        ),
        (
            status = 400,
            description = "The repository settings are invalid or the source limit was reached.",
            body = ErrorResponse
        )
    )
)]
pub(super) async fn add_mapping_source(
    State(state): State<HttpState>,
    body: JsonBody<AddMappingSourceRequest>,
) -> Result<(StatusCode, Json<MappingSourceResponse>), HttpError> {
    let Json(body) = body.map_err(invalid_body)?;
    let source = state.application.mappings.add_source(body.into()).await?;
    Ok((StatusCode::CREATED, Json(source.into())))
}

#[utoipa::path(
    delete, path = "/api/v1/mappings/sources/{source_id}",
    tag = "mappings",
    summary = "Remove a Git mapping source",
    description = "Drops the imported records for this source. The remote repository is untouched.",
    params(("source_id" = String, Path, description = "Mapping source ID from the source list.")),
    responses(
        (status = 204, description = "Synchronization no longer uses its mappings."),
        (status = 400, description = "The source does not exist.", body = ErrorResponse)
    )
)]
pub(super) async fn remove_mapping_source(
    State(state): State<HttpState>,
    Path(source_id): Path<String>,
) -> Result<StatusCode, HttpError> {
    state.application.mappings.remove_source(&source_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/mappings/sources/{source_id}/check",
    tag = "mappings",
    summary = "Look for new mappings",
    params(("source_id" = String, Path, description = "Mapping source ID from the source list.")),
    responses(
        (status = 202, description = "The source is checked next."),
        (status = 400, description = "The source does not exist.", body = ErrorResponse)
    )
)]
pub(super) async fn check_mapping_source(
    State(state): State<HttpState>,
    Path(source_id): Path<String>,
) -> Result<StatusCode, HttpError> {
    state.application.mappings.request_check(&source_id).await?;
    Ok(StatusCode::ACCEPTED)
}
