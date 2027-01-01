use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use trakkin_web::{ApiPath, ApiQuery, JsonBody};

use super::audit::{Audit, Target};
use crate::{
    error::ApplicationError,
    http::{
        dto::mappings::{
            CheckMappingRequest, DecideMappingRequest, ExpectedFingerprintRequest, MappingCheck,
            MappingEntriesQuery, MappingEntry, MappingPage, MappingPositionsQuery, MappingQuery,
            MappingSource, MappingSources, MappingState, SaveMappingSourceRequest,
            UpdateMappingSourceEnabledRequest,
        },
        error::{HttpError, ProviderProblem},
        state::HttpState,
    },
    models::{
        auth::User,
        mappings::{
            CheckMapping, DecideMapping, ListMappingPositions, MappingPositionPage,
            OrderMappingSourcesRequest, QueryMappings, SaveMappingRequest, SaveMappingSource,
            SearchMappingEntries, SetMappingSourceEnabled, TargetMapping, TargetMappingSource,
        },
    },
};

const STALE_FINGERPRINT: &str =
    "The fingerprint is stale. Reload the mappings before trying again.";

type StateResult = Result<Json<MappingState>, HttpError>;

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/mappings", get(list_mappings))
        .route("/api/v1/mappings/state", get(get_mapping_state))
        .route("/api/v1/mappings/entries", get(list_mapping_entries))
        .route("/api/v1/mappings/positions", get(list_mapping_positions))
        .route("/api/v1/mapping-sources", get(list_mapping_sources))
}

pub(super) fn administration(audit: &Audit) -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/mappings",
            audit.track("Saved mapping", post(save_mapping)),
        )
        .route("/api/v1/mappings/check", post(check_mapping))
        .route(
            "/api/v1/mappings/{mapping_id}",
            audit.track("Removed mapping", delete(delete_mapping)),
        )
        .route(
            "/api/v1/mappings/{mapping_id}/decision",
            audit.track("Decided mapping", post(decide_mapping)),
        )
        .route(
            "/api/v1/mappings/{mapping_id}/revert",
            audit.track("Reverted mapping", post(revert_mapping)),
        )
        .route(
            "/api/v1/mapping-sources",
            audit.track("Added mapping source", post(create_mapping_source)),
        )
        .route(
            "/api/v1/mapping-sources/order",
            audit.track("Reordered mapping sources", put(order_mapping_sources)),
        )
        .route(
            "/api/v1/mapping-sources/local/export",
            get(export_local_mappings),
        )
        .route(
            "/api/v1/mapping-sources/{source_id}",
            audit
                .track("Changed mapping source", put(update_mapping_source))
                .merge(audit.track("Removed mapping source", delete(delete_mapping_source))),
        )
        .route(
            "/api/v1/mapping-sources/{source_id}/enabled",
            audit.track(
                "Changed mapping source status",
                put(update_mapping_source_enabled),
            ),
        )
        .route(
            "/api/v1/mapping-sources/{source_id}/refresh",
            audit.track("Refreshed mapping source", post(refresh_mapping_source)),
        )
        .layer(DefaultBodyLimit::max(3 * 1024 * 1024))
}

fn state_response(
    result: Result<crate::models::mappings::MappingState, ApplicationError>,
) -> StateResult {
    Ok(Json(result?.into()))
}

#[utoipa::path(
    get, path = "/api/v1/mappings/state",
    tag = "mappings",
    summary = "Get the mapping fingerprint",
    description = "Pass `fingerprint` as `expectedFingerprint` when editing mappings or their sources. \
        If a change conflicts, reload the affected records before trying again.",
    responses(
        (status = 200, description = "The current fingerprint and record counts.", body = MappingState),
        (status = 500, description = "Trakkin could not read the stored mappings.", body = ProviderProblem)
    )
)]
pub(super) async fn get_mapping_state(State(state): State<HttpState>) -> StateResult {
    state_response(state.application.mappings.state().await)
}

#[utoipa::path(
    get, path = "/api/v1/mappings",
    tag = "mappings",
    summary = "Search mappings",
    description = "Returns one record per claim in mapping ID order. The selected source supplies the \
        text. Catalog filtering, membership and example items are limited to your catalog.",
    params(MappingQuery),
    responses(
        (
            status = 200,
            description = "A page of matching records and the fingerprint used to read them.",
            body = MappingPage
        ),
        (status = 400, description = "The filters or cursor are invalid for this query.", body = ProviderProblem),
        (
            status = 409,
            description = "The mappings or the filtered catalog changed. Restart the query.",
            body = ProviderProblem
        ),
        (status = 500, description = "Trakkin could not read the stored mappings.", body = ProviderProblem)
    )
)]
pub(super) async fn list_mappings(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiQuery(parameters): ApiQuery<MappingQuery>,
) -> Result<Json<MappingPage>, HttpError> {
    let page = state
        .application
        .mappings
        .query(QueryMappings {
            user_id: user.id,
            expected_fingerprint: parameters.expected_fingerprint,
            source: parameters.source,
            search: parameters.search,
            canonical_statement: parameters.canonical_statement,
            mapping_id: parameters.mapping_id,
            operator: parameters.operator,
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
    params(MappingEntriesQuery),
    responses(
        (status = 200, description = "Up to 20 matching entries.", body = Vec<MappingEntry>),
        (status = 400, description = "The query parameters are invalid.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not read your catalog.", body = ProviderProblem)
    )
)]
pub(super) async fn list_mapping_entries(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiQuery(parameters): ApiQuery<MappingEntriesQuery>,
) -> Result<Json<Vec<MappingEntry>>, HttpError> {
    let entries = state
        .application
        .mappings
        .search_entries(SearchMappingEntries {
            user_id: user.id,
            query: parameters.search,
            library_id: parameters.library_id,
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
    params(MappingPositionsQuery),
    responses(
        (status = 200, description = "A page of positions.", body = MappingPositionPage),
        (status = 400, description = "The query parameters or cursor are invalid.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not read your catalog.", body = ProviderProblem)
    )
)]
pub(super) async fn list_mapping_positions(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiQuery(parameters): ApiQuery<MappingPositionsQuery>,
) -> Result<Json<MappingPositionPage>, HttpError> {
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
    Ok(Json(positions))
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
        (status = 400, description = "The request body is invalid.", body = ProviderProblem)
    )
)]
pub(super) async fn check_mapping(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    JsonBody(body): JsonBody<CheckMappingRequest>,
) -> Result<Json<MappingCheck>, HttpError> {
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
    request_body = SaveMappingRequest,
    responses(
        (status = 200, description = "Mapping counts and the new fingerprint.", body = MappingState),
        (status = 400, description = "The document or replacement is invalid.", body = ProviderProblem),
        (status = 409, description = STALE_FINGERPRINT, body = ProviderProblem)
    )
)]
pub(super) async fn save_mapping(
    State(state): State<HttpState>,
    JsonBody(body): JsonBody<SaveMappingRequest>,
) -> StateResult {
    state_response(state.application.mappings.save(body).await)
}

#[utoipa::path(
    post, path = "/api/v1/mappings/{mapping_id}/decision",
    tag = "mappings",
    summary = "Reject or reinstate a mapping",
    description = "Rejecting a claim adds a local exclusion. Reinstating it removes the exclusion and \
        restores any local record it displaced. Edit an authored negative assertion instead of \
        reinstating it.",
    params(("mapping_id" = String, Path, description = "Mapping ID from a mapping search result.")),
    request_body = DecideMappingRequest,
    responses(
        (status = 200, description = "The mapping state after the decision.", body = MappingState),
        (
            status = 400,
            description = "The claim does not exist or the decision cannot be applied.",
            body = ProviderProblem
        ),
        (status = 409, description = STALE_FINGERPRINT, body = ProviderProblem)
    )
)]
pub(super) async fn decide_mapping(
    State(state): State<HttpState>,
    ApiPath(mapping_id): ApiPath<String>,
    JsonBody(body): JsonBody<DecideMappingRequest>,
) -> StateResult {
    state_response(
        state
            .application
            .mappings
            .decide(DecideMapping {
                expected_fingerprint: body.expected_fingerprint,
                mapping_id,
                rejected: body.rejected,
            })
            .await,
    )
}

#[utoipa::path(
    post, path = "/api/v1/mappings/{mapping_id}/revert",
    tag = "mappings",
    summary = "Revert a local mapping change",
    description = "If a local exclusion replaced an authored record, this restores that record. \
        Otherwise it removes the local override.",
    params(("mapping_id" = String, Path, description = "Mapping ID from a mapping search result.")),
    request_body = ExpectedFingerprintRequest,
    responses(
        (status = 200, description = "The mapping state after the revert.", body = MappingState),
        (status = 400, description = "There is no local change to revert.", body = ProviderProblem),
        (status = 409, description = STALE_FINGERPRINT, body = ProviderProblem)
    )
)]
pub(super) async fn revert_mapping(
    State(state): State<HttpState>,
    ApiPath(mapping_id): ApiPath<String>,
    JsonBody(body): JsonBody<ExpectedFingerprintRequest>,
) -> StateResult {
    state_response(
        state
            .application
            .mappings
            .revert(TargetMapping {
                expected_fingerprint: body.expected_fingerprint,
                mapping_id,
            })
            .await,
    )
}

#[utoipa::path(
    delete, path = "/api/v1/mappings/{mapping_id}",
    tag = "mappings",
    summary = "Delete a local mapping",
    description = "Removes the local record for this claim. A copy from another enabled source can \
        become visible again.",
    params(("mapping_id" = String, Path, description = "Mapping ID from a mapping search result.")),
    request_body = ExpectedFingerprintRequest,
    responses(
        (status = 200, description = "The mapping state after deletion.", body = MappingState),
        (status = 400, description = "The claim has no local record.", body = ProviderProblem),
        (status = 409, description = STALE_FINGERPRINT, body = ProviderProblem)
    )
)]
pub(super) async fn delete_mapping(
    State(state): State<HttpState>,
    ApiPath(mapping_id): ApiPath<String>,
    JsonBody(body): JsonBody<ExpectedFingerprintRequest>,
) -> StateResult {
    state_response(
        state
            .application
            .mappings
            .delete(TargetMapping {
                expected_fingerprint: body.expected_fingerprint,
                mapping_id,
            })
            .await,
    )
}

#[utoipa::path(
    get, path = "/api/v1/mapping-sources",
    tag = "mappings",
    summary = "List mapping sources",
    description = "Sources appear in priority order. Check `revision` and `lastError` to distinguish a \
        successful import from a failed refresh.",
    responses(
        (
            status = 200,
            description = "Local and Git sources with their shared fingerprint.",
            body = MappingSources
        ),
        (status = 500, description = "Trakkin could not read the stored mappings.", body = ProviderProblem)
    )
)]
pub(super) async fn list_mapping_sources(
    State(state): State<HttpState>,
) -> Result<Json<MappingSources>, HttpError> {
    let snapshot = state.application.mappings.sources().await?;
    let sources = snapshot
        .sources
        .into_iter()
        .map(MappingSource::from)
        .collect();
    Ok(Json(MappingSources {
        fingerprint: snapshot.fingerprint,
        sources,
    }))
}

#[utoipa::path(
    get, path = "/api/v1/mapping-sources/local/export",
    tag = "mappings",
    summary = "Export local mappings",
    description = "Downloads authored records in mapping ID order. Local exclusions and records fetched \
        from Git are omitted.",
    responses(
        (status = 200, description = "A plain-text mapping document.", body = String, content_type = "text/plain"),
        (status = 500, description = "Trakkin could not read the stored mappings.", body = ProviderProblem)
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
    post, path = "/api/v1/mapping-sources",
    tag = "mappings",
    summary = "Add a Git mapping source",
    description = "Adds the repository at the end of the priority list. Trakkin schedules a fetch \
        immediately if the source is enabled.",
    request_body = SaveMappingSourceRequest,
    responses(
        (
            status = 201,
            description = "The mapping state before the first background import.",
            body = MappingState
        ),
        (
            status = 400,
            description = "The repository settings are invalid or the source limit was reached.",
            body = ProviderProblem
        ),
        (status = 409, description = STALE_FINGERPRINT, body = ProviderProblem)
    )
)]
pub(super) async fn create_mapping_source(
    State(state): State<HttpState>,
    JsonBody(body): JsonBody<SaveMappingSourceRequest>,
) -> Result<impl IntoResponse, HttpError> {
    let target = Target(body.display_name.clone());
    let result = state
        .application
        .mappings
        .save_source(source_command(None, body))
        .await;
    Ok((
        StatusCode::CREATED,
        Extension(target),
        state_response(result)?,
    ))
}

#[utoipa::path(
    put, path = "/api/v1/mapping-sources/{source_id}",
    tag = "mappings",
    summary = "Change a Git mapping source",
    description = "Changing the URL or branch removes the previous checkout's records immediately. The \
        replacement contributes mappings after its first successful import.",
    params(("source_id" = String, Path, description = "Mapping source ID from the source list.")),
    request_body = SaveMappingSourceRequest,
    responses(
        (status = 200, description = "The mapping state after saving the settings.", body = MappingState),
        (
            status = 400,
            description = "The source is not a Git source or its settings are invalid.",
            body = ProviderProblem
        ),
        (status = 409, description = STALE_FINGERPRINT, body = ProviderProblem)
    )
)]
pub(super) async fn update_mapping_source(
    State(state): State<HttpState>,
    ApiPath(source_id): ApiPath<String>,
    JsonBody(body): JsonBody<SaveMappingSourceRequest>,
) -> StateResult {
    state_response(
        state
            .application
            .mappings
            .save_source(source_command(Some(source_id), body))
            .await,
    )
}

#[utoipa::path(
    delete, path = "/api/v1/mapping-sources/{source_id}",
    tag = "mappings",
    summary = "Remove a Git mapping source",
    description = "Drops the imported records for this source. The remote repository is untouched.",
    params(("source_id" = String, Path, description = "Mapping source ID from the source list.")),
    request_body = ExpectedFingerprintRequest,
    responses(
        (status = 200, description = "The mapping state without this source.", body = MappingState),
        (status = 400, description = "The source is unknown or local.", body = ProviderProblem),
        (status = 409, description = STALE_FINGERPRINT, body = ProviderProblem)
    )
)]
pub(super) async fn delete_mapping_source(
    State(state): State<HttpState>,
    ApiPath(source_id): ApiPath<String>,
    JsonBody(body): JsonBody<ExpectedFingerprintRequest>,
) -> StateResult {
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
    put, path = "/api/v1/mapping-sources/{source_id}/enabled",
    tag = "mappings",
    summary = "Enable or disable a mapping source",
    description = "Disabling a source excludes its records from resolution but keeps them cached. \
        Re-enabling a Git source schedules a check.",
    params(("source_id" = String, Path, description = "Mapping source ID from the source list.")),
    request_body = UpdateMappingSourceEnabledRequest,
    responses(
        (status = 200, description = "The mapping state with the new selection.", body = MappingState),
        (status = 400, description = "The source or selection is invalid.", body = ProviderProblem),
        (status = 409, description = STALE_FINGERPRINT, body = ProviderProblem)
    )
)]
pub(super) async fn update_mapping_source_enabled(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<String>,
    JsonBody(body): JsonBody<UpdateMappingSourceEnabledRequest>,
) -> StateResult {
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
    put, path = "/api/v1/mapping-sources/order",
    tag = "mappings",
    summary = "Set mapping source priority",
    description = "List every source ID exactly once, including disabled sources and `local`. The first \
        ID has the highest priority.",
    request_body = OrderMappingSourcesRequest,
    responses(
        (status = 200, description = "The mapping state after reordering.", body = MappingState),
        (
            status = 400,
            description = "The order omits a source or contains an unknown or duplicate ID.",
            body = ProviderProblem
        ),
        (status = 409, description = STALE_FINGERPRINT, body = ProviderProblem)
    )
)]
pub(super) async fn order_mapping_sources(
    State(state): State<HttpState>,
    JsonBody(body): JsonBody<OrderMappingSourcesRequest>,
) -> StateResult {
    state_response(state.application.mappings.order_sources(body).await)
}

#[utoipa::path(
    post, path = "/api/v1/mapping-sources/{source_id}/refresh",
    tag = "mappings",
    summary = "Request a mapping refresh",
    description = "Schedules a check of the configured Git branch. Read the source's check times and \
        revision to see when the import finishes.",
    params(("source_id" = String, Path, description = "Mapping source ID from the source list.")),
    request_body = ExpectedFingerprintRequest,
    responses(
        (status = 202, description = "The mapping state when the check was scheduled.", body = MappingState),
        (status = 400, description = "Only enabled Git sources can be refreshed.", body = ProviderProblem),
        (status = 409, description = STALE_FINGERPRINT, body = ProviderProblem)
    )
)]
pub(super) async fn refresh_mapping_source(
    State(state): State<HttpState>,
    ApiPath(source_id): ApiPath<String>,
    JsonBody(body): JsonBody<ExpectedFingerprintRequest>,
) -> Result<(StatusCode, Json<MappingState>), HttpError> {
    Ok((
        StatusCode::ACCEPTED,
        state_response(
            state
                .application
                .mappings
                .refresh_source(TargetMappingSource {
                    expected_fingerprint: body.expected_fingerprint,
                    id: source_id,
                })
                .await,
        )?,
    ))
}
