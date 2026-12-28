use axum::{
    Extension, Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};

use super::audit::{Audit, Target};
use crate::{
    error::ApplicationError,
    http::{
        dto::mappings::{
            CheckMappingRequest, DecideMappingRequest, ExpectedFingerprintRequest, MappingCheck,
            MappingEntriesParameters, MappingEntry, MappingPage, MappingPositions,
            MappingPositionsParameters, MappingQueryParameters, MappingSourceResponse,
            MappingSourcesResponse, MappingStateResponse, OrderMappingSources, SaveMapping,
            SaveMappingSourceRequest, SetMappingSourceEnabledRequest,
        },
        error::{ErrorResponse, HttpError},
        state::HttpState,
    },
    models::{
        auth::User,
        mappings::{
            CheckMapping, DecideMapping, ListMappingPositions, MappingStateSnapshot, QueryMappings,
            SaveMappingSource, SearchMappingEntries, SetMappingSourceEnabled, TargetMapping,
            TargetMappingSource,
        },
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
        .route("/api/v1/mappings/entries", get(mapping_entries))
        .route("/api/v1/mappings/positions", get(mapping_positions))
        .route("/api/v1/mappings/sources", get(mapping_sources))
}

pub(super) fn administration(audit: &Audit) -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/mappings",
            audit.track("Saved mapping", post(save_mapping)),
        )
        .route("/api/v1/mappings/check", post(check_mapping))
        .route(
            "/api/v1/mappings/{claim_id}",
            audit.track("Removed mapping", delete(delete_mapping)),
        )
        .route(
            "/api/v1/mappings/{claim_id}/decision",
            audit.track("Decided mapping", post(decide_mapping)),
        )
        .route(
            "/api/v1/mappings/{claim_id}/revert",
            audit.track("Reverted mapping", post(revert_mapping)),
        )
        .route(
            "/api/v1/mappings/sources",
            audit.track("Added mapping source", post(create_mapping_source)),
        )
        .route(
            "/api/v1/mappings/sources/order",
            audit.track("Reordered mapping sources", put(order_mapping_sources)),
        )
        .route(
            "/api/v1/mappings/sources/local/export",
            get(export_local_mappings),
        )
        .route(
            "/api/v1/mappings/sources/{source_id}",
            audit
                .track("Changed mapping source", put(update_mapping_source))
                .merge(audit.track("Removed mapping source", delete(delete_mapping_source))),
        )
        .route(
            "/api/v1/mappings/sources/{source_id}/enabled",
            audit.track(
                "Changed mapping source status",
                post(set_mapping_source_enabled),
            ),
        )
        .route(
            "/api/v1/mappings/sources/{source_id}/refresh",
            audit.track("Refreshed mapping source", post(refresh_mapping_source)),
        )
        .layer(DefaultBodyLimit::max(3 * 1024 * 1024))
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
    description = "Pass `fingerprint` as `expectedFingerprint` when editing mappings or their sources. \
        If a change conflicts, reload the affected records before trying again.",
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
        text. Catalog filtering, membership and example items are limited to your catalog.",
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
    Extension(user): Extension<User>,
    parameters: Result<Query<MappingQueryParameters>, QueryRejection>,
) -> Result<Json<MappingPage>, HttpError> {
    let Query(parameters) = parameters.map_err(invalid_query)?;
    let page = state
        .application
        .mappings
        .query(QueryMappings {
            user_id: user.id,
            expected_fingerprint: parameters.expected_fingerprint,
            source: parameters.source,
            search: parameters.search,
            canonical_statement: parameters.canonical_statement,
            claim_id: parameters.claim_id,
            operator: parameters.operator.map(Into::into),
            endpoint: parameters.endpoint,
            catalog_only: parameters.catalog_only,
            limit: parameters.limit.unwrap_or(50),
            cursor: parameters.cursor,
        })
        .await?;
    Ok(Json(MappingPage::from_page(page, state.public_url())))
}

#[utoipa::path(
    get, path = "/api/v1/mappings/entries",
    tag = "mappings",
    summary = "Search catalog entries",
    description = "Finds tracked items in your catalog by title or exact reference and returns one \
        entry per direct reference. An exact reference ranks first, then exact titles, title \
        prefixes and items without a parent. Remaining ties sort by title. Parts list the \
        selections your catalog uses within each entry.",
    params(MappingEntriesParameters),
    responses(
        (status = 200, description = "Up to 20 matching entries.", body = Vec<MappingEntry>),
        (status = 400, description = "The query parameters are invalid.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not read your catalog.", body = ErrorResponse)
    )
)]
pub(super) async fn mapping_entries(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    parameters: Result<Query<MappingEntriesParameters>, QueryRejection>,
) -> Result<Json<Vec<MappingEntry>>, HttpError> {
    let Query(parameters) = parameters.map_err(invalid_query)?;
    let entries = state
        .application
        .mappings
        .search_entries(SearchMappingEntries {
            user_id: user.id,
            query: parameters.search,
            source_id: parameters.source_id,
        })
        .await?;
    Ok(Json(
        entries
            .into_iter()
            .map(|entry| MappingEntry::from_entry(entry, state.public_url()))
            .collect(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/mappings/positions",
    tag = "mappings",
    summary = "List positions within an entry",
    description = "Lists the distinct positions within a part of an entry that tracked items in \
        your catalog select. Positions sort by their values.",
    params(MappingPositionsParameters),
    responses(
        (status = 200, description = "A page of positions.", body = MappingPositions),
        (status = 400, description = "The query parameters or cursor are invalid.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not read your catalog.", body = ErrorResponse)
    )
)]
pub(super) async fn mapping_positions(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    parameters: Result<Query<MappingPositionsParameters>, QueryRejection>,
) -> Result<Json<MappingPositions>, HttpError> {
    let Query(parameters) = parameters.map_err(invalid_query)?;
    let positions = state
        .application
        .mappings
        .positions(ListMappingPositions {
            user_id: user.id,
            reference: parameters.reference,
            target: parameters.target,
            cursor: parameters.cursor,
        })
        .await?;
    Ok(Json(positions.into()))
}

#[utoipa::path(
    post, path = "/api/v1/mappings/check",
    tag = "mappings",
    summary = "Check a mapping",
    description = "Parses and evaluates mapping text without saving it. With a form, the form \
        replaces the statement of the single record in the text. Problems are returned as \
        diagnostics. A diagnostic that belongs to one selection of the form gives its location.",
    request_body = CheckMappingRequest,
    responses(
        (status = 200, description = "The canonical text, its form and any problems.", body = MappingCheck),
        (status = 400, description = "The request body is invalid.", body = ErrorResponse)
    )
)]
pub(super) async fn check_mapping(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    body: JsonBody<CheckMappingRequest>,
) -> Result<Json<MappingCheck>, HttpError> {
    let Json(body) = body.map_err(invalid_body)?;
    let check = state
        .application
        .mappings
        .check(CheckMapping {
            user_id: user.id,
            text: body.text,
            form: body.form,
        })
        .await?;
    Ok(Json(MappingCheck::from_check(check, state.public_url())))
}

#[utoipa::path(
    post, path = "/api/v1/mappings",
    tag = "mappings",
    summary = "Save local mappings",
    description = "Submit one or more records in a single document. If any record fails validation, \
        none are saved. To replace a claim, supply `replaces` with exactly one record.",
    request_body = SaveMapping,
    responses(
        (status = 200, description = "Mapping counts and the new fingerprint.", body = MappingStateResponse),
        (status = 400, description = "The document or replacement is invalid.", body = ErrorResponse),
        (status = 409, description = STALE_FINGERPRINT, body = ErrorResponse)
    )
)]
pub(super) async fn save_mapping(
    State(state): State<HttpState>,
    body: JsonBody<SaveMapping>,
) -> StateResult {
    let Json(body) = body.map_err(invalid_body)?;
    state_response(state.application.mappings.save(body.into()).await)
}

#[utoipa::path(
    post, path = "/api/v1/mappings/{claim_id}/decision",
    tag = "mappings",
    summary = "Reject or reinstate a mapping",
    description = "Rejecting a claim adds a local exclusion. Reinstating it removes the exclusion and \
        restores any local record it displaced. Edit an authored negative assertion instead of \
        reinstating it.",
    params(("claim_id" = String, Path, description = "Claim ID from a mapping search result.")),
    request_body = DecideMappingRequest,
    responses(
        (status = 200, description = "The mapping state after the decision.", body = MappingStateResponse),
        (
            status = 400,
            description = "The claim does not exist or the decision cannot be applied.",
            body = ErrorResponse
        ),
        (status = 409, description = STALE_FINGERPRINT, body = ErrorResponse)
    )
)]
pub(super) async fn decide_mapping(
    State(state): State<HttpState>,
    Path(claim_id): Path<String>,
    body: JsonBody<DecideMappingRequest>,
) -> StateResult {
    let Json(body) = body.map_err(invalid_body)?;
    state_response(
        state
            .application
            .mappings
            .decide(DecideMapping {
                expected_fingerprint: body.expected_fingerprint,
                claim_id,
                rejected: body.rejected,
            })
            .await,
    )
}

#[utoipa::path(
    post, path = "/api/v1/mappings/{claim_id}/revert",
    tag = "mappings",
    summary = "Revert a local mapping change",
    description = "If a local exclusion replaced an authored record, this restores that record. \
        Otherwise it removes the local override.",
    params(("claim_id" = String, Path, description = "Claim ID from a mapping search result.")),
    request_body = ExpectedFingerprintRequest,
    responses(
        (status = 200, description = "The mapping state after the revert.", body = MappingStateResponse),
        (status = 400, description = "There is no local change to revert.", body = ErrorResponse),
        (status = 409, description = STALE_FINGERPRINT, body = ErrorResponse)
    )
)]
pub(super) async fn revert_mapping(
    State(state): State<HttpState>,
    Path(claim_id): Path<String>,
    body: JsonBody<ExpectedFingerprintRequest>,
) -> StateResult {
    let Json(body) = body.map_err(invalid_body)?;
    state_response(
        state
            .application
            .mappings
            .revert(TargetMapping {
                expected_fingerprint: body.expected_fingerprint,
                claim_id,
            })
            .await,
    )
}

#[utoipa::path(
    delete, path = "/api/v1/mappings/{claim_id}",
    tag = "mappings",
    summary = "Delete a local mapping",
    description = "Removes the local record for this claim. A copy from another enabled source can \
        become visible again.",
    params(("claim_id" = String, Path, description = "Claim ID from a mapping search result.")),
    request_body = ExpectedFingerprintRequest,
    responses(
        (status = 200, description = "The mapping state after deletion.", body = MappingStateResponse),
        (status = 400, description = "The claim has no local record.", body = ErrorResponse),
        (status = 409, description = STALE_FINGERPRINT, body = ErrorResponse)
    )
)]
pub(super) async fn delete_mapping(
    State(state): State<HttpState>,
    Path(claim_id): Path<String>,
    body: JsonBody<ExpectedFingerprintRequest>,
) -> StateResult {
    let Json(body) = body.map_err(invalid_body)?;
    state_response(
        state
            .application
            .mappings
            .delete(TargetMapping {
                expected_fingerprint: body.expected_fingerprint,
                claim_id,
            })
            .await,
    )
}

#[utoipa::path(
    get, path = "/api/v1/mappings/sources",
    tag = "mappings",
    summary = "List mapping sources",
    description = "Sources appear in priority order. Check `revision` and `lastError` to distinguish a \
        successful import from a failed refresh.",
    responses(
        (
            status = 200,
            description = "Local and Git sources with their shared fingerprint.",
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

#[utoipa::path(
    get, path = "/api/v1/mappings/sources/local/export",
    tag = "mappings",
    summary = "Export local mappings",
    description = "Downloads authored records in claim ID order. Local exclusions and records fetched \
        from Git are omitted.",
    responses(
        (status = 200, description = "A plain-text mapping document.", body = String, content_type = "text/plain"),
        (status = 500, description = "Trakkin could not read the stored mappings.", body = ErrorResponse)
    )
)]
pub(super) async fn export_local_mappings(
    State(state): State<HttpState>,
) -> Result<Response, HttpError> {
    let document = state.application.mappings.export_local().await?;
    Ok((
        [
            (CONTENT_TYPE, "text/plain; charset=utf-8"),
            (CONTENT_DISPOSITION, "attachment; filename=\"local.trk\""),
            (CACHE_CONTROL, "no-store"),
        ],
        document,
    )
        .into_response())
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
) -> Result<impl IntoResponse, HttpError> {
    let Json(body) = body.map_err(invalid_body)?;
    let target = Target(body.display_name.clone());
    let result = state
        .application
        .mappings
        .save_source(source_command(None, body))
        .await;
    Ok((Extension(target), state_response(result)?))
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
            description = "The source is not a Git source or its settings are invalid.",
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
        (status = 400, description = "The source is unknown or local.", body = ErrorResponse),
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
    description = "List every source ID exactly once, including disabled sources and `local`. The first \
        ID has the highest priority.",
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
        (status = 400, description = "Only enabled Git sources can be refreshed.", body = ErrorResponse),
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
