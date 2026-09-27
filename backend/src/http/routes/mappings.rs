use axum::{
    Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    routing::{get, post, put},
};

use crate::{
    error::ApplicationError,
    http::{
        dto::mappings::{
            ExpectedFingerprintRequest, MappingPage, MappingQueryParameters, MappingSourceResponse,
            MappingSourcesResponse, MappingStateResponse, OrderMappingSources,
            SaveMappingSourceRequest, SetMappingSourceEnabledRequest,
        },
        error::{ErrorResponse, HttpError},
        state::HttpState,
    },
    models::mappings::{
        MappingStateSnapshot, QueryMappings, SaveMappingSource, SetMappingSourceEnabled,
        TargetMappingSource,
    },
};

const STALE_FINGERPRINT: &str =
    "The fingerprint is stale. Reload the mappings before trying again.";

type JsonBody<T> = Result<Json<T>, JsonRejection>;
type StateResult = Result<Json<MappingStateResponse>, HttpError>;

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/mappings", get(query_mappings))
        .route("/api/v1/mappings/state", get(mapping_state))
        .route(
            "/api/v1/mappings/sources",
            get(mapping_sources).post(create_mapping_source),
        )
        .route("/api/v1/mappings/sources/order", put(order_mapping_sources))
        .route(
            "/api/v1/mappings/sources/{source_id}",
            put(update_mapping_source).delete(delete_mapping_source),
        )
        .route(
            "/api/v1/mappings/sources/{source_id}/enabled",
            post(set_mapping_source_enabled),
        )
        .route(
            "/api/v1/mappings/sources/{source_id}/refresh",
            post(refresh_mapping_source),
        )
}

fn state_response(result: Result<MappingStateSnapshot, ApplicationError>) -> StateResult {
    Ok(Json(result?.into()))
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
    description = "Pass `fingerprint` as `expectedFingerprint` when editing mapping sources.",
    responses(
        (status = 200, description = "The current fingerprint and record counts.", body = MappingStateResponse),
        (status = 500, description = "Trakkin could not read the stored mappings.", body = ErrorResponse)
    )
)]
pub(super) async fn mapping_state(State(state): State<HttpState>) -> StateResult {
    state_response(state.application.mappings.state().await)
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
    description = "Sources appear in priority order. The file `mappings.trk` in the data directory comes \
        before all of them. Check `revision` and `lastError` to distinguish a successful import from a \
        failed refresh.",
    responses(
        (
            status = 200,
            description = "Git sources with their shared fingerprint.",
            body = MappingSourcesResponse
        ),
        (status = 500, description = "Trakkin could not read the stored mappings.", body = ErrorResponse)
    )
)]
pub(super) async fn mapping_sources(
    State(state): State<HttpState>,
) -> Result<Json<MappingSourcesResponse>, HttpError> {
    let snapshot = state.application.mappings.sources().await?;
    let sources = snapshot
        .sources
        .into_iter()
        .map(MappingSourceResponse::try_from)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| ApplicationError::internal("mapping source timestamp is invalid"))?;
    Ok(Json(MappingSourcesResponse {
        fingerprint: snapshot.fingerprint,
        sources,
    }))
}

fn source_command(id: Option<String>, body: SaveMappingSourceRequest) -> SaveMappingSource {
    SaveMappingSource {
        expected_fingerprint: body.expected_fingerprint,
        id,
        display_name: body.display_name,
        url: body.url,
        branch: body.branch,
        interval_minutes: body.interval_minutes,
        enabled: body.enabled,
    }
}

#[utoipa::path(
    post, path = "/api/v1/mappings/sources",
    tag = "mappings",
    summary = "Add a Git mapping source",
    description = "Adds the repository at the end of the priority list. Trakkin schedules a fetch \
        immediately if the source is enabled.",
    request_body = SaveMappingSourceRequest,
    responses(
        (
            status = 200,
            description = "The mapping state before the first background import.",
            body = MappingStateResponse
        ),
        (
            status = 400,
            description = "The repository settings are invalid or the source limit was reached.",
            body = ErrorResponse
        ),
        (status = 409, description = STALE_FINGERPRINT, body = ErrorResponse)
    )
)]
pub(super) async fn create_mapping_source(
    State(state): State<HttpState>,
    body: JsonBody<SaveMappingSourceRequest>,
) -> StateResult {
    let Json(body) = body.map_err(invalid_body)?;
    state_response(
        state
            .application
            .mappings
            .save_source(source_command(None, body))
            .await,
    )
}

#[utoipa::path(
    put, path = "/api/v1/mappings/sources/{source_id}",
    tag = "mappings",
    summary = "Change a Git mapping source",
    description = "Changing the URL or branch removes the previous checkout's records immediately. The \
        replacement contributes mappings after its first successful import.",
    params(("source_id" = String, Path, description = "Mapping source ID from the source list.")),
    request_body = SaveMappingSourceRequest,
    responses(
        (status = 200, description = "The mapping state after saving the settings.", body = MappingStateResponse),
        (
            status = 400,
            description = "The source does not exist or its settings are invalid.",
            body = ErrorResponse
        ),
        (status = 409, description = STALE_FINGERPRINT, body = ErrorResponse)
    )
)]
pub(super) async fn update_mapping_source(
    State(state): State<HttpState>,
    Path(source_id): Path<String>,
    body: JsonBody<SaveMappingSourceRequest>,
) -> StateResult {
    let Json(body) = body.map_err(invalid_body)?;
    state_response(
        state
            .application
            .mappings
            .save_source(source_command(Some(source_id), body))
            .await,
    )
}

#[utoipa::path(
    delete, path = "/api/v1/mappings/sources/{source_id}",
    tag = "mappings",
    summary = "Remove a Git mapping source",
    description = "Drops the imported records for this source. The remote repository is untouched.",
    params(("source_id" = String, Path, description = "Mapping source ID from the source list.")),
    request_body = ExpectedFingerprintRequest,
    responses(
        (status = 200, description = "The mapping state without this source.", body = MappingStateResponse),
        (status = 400, description = "The source does not exist.", body = ErrorResponse),
        (status = 409, description = STALE_FINGERPRINT, body = ErrorResponse)
    )
)]
pub(super) async fn delete_mapping_source(
    State(state): State<HttpState>,
    Path(source_id): Path<String>,
    body: JsonBody<ExpectedFingerprintRequest>,
) -> StateResult {
    let Json(body) = body.map_err(invalid_body)?;
    state_response(
        state
            .application
            .mappings
            .delete_source(TargetMappingSource {
                expected_fingerprint: body.expected_fingerprint,
                id: source_id,
            })
            .await,
    )
}

#[utoipa::path(
    post, path = "/api/v1/mappings/sources/{source_id}/enabled",
    tag = "mappings",
    summary = "Enable or disable a mapping source",
    description = "Disabling a source excludes its records from resolution but keeps them cached. \
        Re-enabling a Git source schedules a check.",
    params(("source_id" = String, Path, description = "Mapping source ID from the source list.")),
    request_body = SetMappingSourceEnabledRequest,
    responses(
        (status = 200, description = "The mapping state with the new selection.", body = MappingStateResponse),
        (status = 400, description = "The source or selection is invalid.", body = ErrorResponse),
        (status = 409, description = STALE_FINGERPRINT, body = ErrorResponse)
    )
)]
pub(super) async fn set_mapping_source_enabled(
    State(state): State<HttpState>,
    Path(id): Path<String>,
    body: JsonBody<SetMappingSourceEnabledRequest>,
) -> StateResult {
    let Json(body) = body.map_err(invalid_body)?;
    state_response(
        state
            .application
            .mappings
            .set_source_enabled(SetMappingSourceEnabled {
                expected_fingerprint: body.expected_fingerprint,
                id,
                enabled: body.enabled,
            })
            .await,
    )
}

#[utoipa::path(
    put, path = "/api/v1/mappings/sources/order",
    tag = "mappings",
    summary = "Set mapping source priority",
    description = "List every source ID exactly once, including disabled sources. The first ID \
        has the highest priority.",
    request_body = OrderMappingSources,
    responses(
        (status = 200, description = "The mapping state after reordering.", body = MappingStateResponse),
        (
            status = 400,
            description = "The order omits a source or contains an unknown or duplicate ID.",
            body = ErrorResponse
        ),
        (status = 409, description = STALE_FINGERPRINT, body = ErrorResponse)
    )
)]
pub(super) async fn order_mapping_sources(
    State(state): State<HttpState>,
    body: JsonBody<OrderMappingSources>,
) -> StateResult {
    let Json(body) = body.map_err(invalid_body)?;
    state_response(state.application.mappings.order_sources(body.into()).await)
}

#[utoipa::path(
    post, path = "/api/v1/mappings/sources/{source_id}/refresh",
    tag = "mappings",
    summary = "Request a mapping refresh",
    description = "Schedules a check of the configured Git branch. Read the source's check times and \
        revision to see when the import finishes.",
    params(("source_id" = String, Path, description = "Mapping source ID from the source list.")),
    request_body = ExpectedFingerprintRequest,
    responses(
        (status = 200, description = "The mapping state when the check was scheduled.", body = MappingStateResponse),
        (status = 400, description = "Only enabled sources can be refreshed.", body = ErrorResponse),
        (status = 409, description = STALE_FINGERPRINT, body = ErrorResponse)
    )
)]
pub(super) async fn refresh_mapping_source(
    State(state): State<HttpState>,
    Path(source_id): Path<String>,
    body: JsonBody<ExpectedFingerprintRequest>,
) -> StateResult {
    let Json(body) = body.map_err(invalid_body)?;
    state_response(
        state
            .application
            .mappings
            .refresh_source(TargetMappingSource {
                expected_fingerprint: body.expected_fingerprint,
                id: source_id,
            })
            .await,
    )
}
