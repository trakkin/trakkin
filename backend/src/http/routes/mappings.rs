use axum::{
    Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::StatusCode,
    routing::{delete, get, post},
};

use crate::{
    http::{
        dto::mappings::{
            AddMappingSourceRequest, MappingPage, MappingQueryParameters, MappingSourceResponse,
            MappingStateResponse,
        },
        error::{ErrorResponse, HttpError},
        state::HttpState,
    },
    models::mappings::QueryMappings,
};

type JsonBody<T> = Result<Json<T>, JsonRejection>;

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/mappings", get(query_mappings))
        .route("/api/v1/mappings/state", get(mapping_state))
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

fn invalid_query(_: QueryRejection) -> HttpError {
    HttpError::invalid_request("query parameters are invalid")
}

#[utoipa::path(
    get, path = "/api/v1/mappings/state",
    tag = "mappings",
    summary = "Get the mapping fingerprint",
    description = "The fingerprint changes with the mappings and their sources.",
    responses(
        (status = 200, description = "The current fingerprint and record counts.", body = MappingStateResponse),
        (status = 500, description = "Trakkin could not read the stored mappings.", body = ErrorResponse)
    )
)]
pub(super) async fn mapping_state(
    State(state): State<HttpState>,
) -> Result<Json<MappingStateResponse>, HttpError> {
    Ok(Json(state.application.mappings.state().await?.into()))
}

#[utoipa::path(
    get, path = "/api/v1/mappings",
    tag = "mappings",
    summary = "Search mappings",
    description = "Returns one record per claim in claim ID order. The selected source supplies the \
        text. Catalog filtering and membership are limited to your catalog.",
    params(MappingQueryParameters),
    responses(
        (
            status = 200,
            description = "A page of matching records and the fingerprint used to read them.",
            body = MappingPage
        ),
        (status = 400, description = "The filters or cursor are invalid for this query.", body = ErrorResponse),
        (
            status = 409,
            description = "The mappings or the filtered catalog changed. Restart the query.",
            body = ErrorResponse
        ),
        (status = 500, description = "Trakkin could not read the stored mappings.", body = ErrorResponse)
    )
)]
pub(super) async fn query_mappings(
    State(state): State<HttpState>,
    parameters: Result<Query<MappingQueryParameters>, QueryRejection>,
) -> Result<Json<MappingPage>, HttpError> {
    let Query(parameters) = parameters.map_err(invalid_query)?;
    let page = state
        .application
        .mappings
        .query(QueryMappings {
            expected_fingerprint: parameters.expected_fingerprint,
            source: parameters.source,
            search: parameters.search,
            operator: parameters.operator.map(Into::into),
            endpoint: parameters.endpoint,
            catalog_only: parameters.catalog_only,
            limit: parameters.limit.unwrap_or(50),
            cursor: parameters.cursor,
        })
        .await?;
    Ok(Json(page.into()))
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
