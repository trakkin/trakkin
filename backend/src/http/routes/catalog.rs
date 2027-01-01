use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use trakkin_provider_sdk::Namespace;
use trakkin_web::{ApiPath, ApiQuery, JsonBody};
use uuid::Uuid;

use crate::{
    http::{
        dto::{
            catalog::{CatalogPage, IdentifierSettings, Item, ItemIdentifier, ItemIdentifiers},
            sync::RunDetail,
        },
        error::{HttpError, ProviderProblem},
        state::HttpState,
    },
    models::{
        auth::User,
        catalog::{ContentAddress, EventPage, Field, IdentifierPrecedence, Profile},
        mappings::{ItemMapping, ResolveMappingUnits},
        sync::{Edit, Lock, LockMode},
    },
    storage::catalog::{Browse, CatalogFilter, Checkpoint, Scan},
};

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ItemPath {
    /// Library that contains the item.
    library_id: Uuid,
    /// Hex-encoded UTF-8 item key. For example, `42` becomes `3432`.
    item_key: String,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Namespaces to try first, in order, and namespaces never used for matching."
)]
pub(super) struct UpdateIdentifierSettingsRequest {
    preferred: Vec<String>,
    ignored: Vec<String>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct CheckpointQuery {
    /// Defaults to 25, up to 100.
    limit: Option<u32>,
    /// ID of the last checkpoint on the previous page.
    cursor: Option<Uuid>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct VersionQuery {
    /// Original item key. Omit to search retained titles.
    key: Option<String>,
    /// Defaults to 25, up to 100.
    limit: Option<u32>,
    /// Text in the last tracked title.
    search: Option<String>,
    /// Use the previous page's nextCursor with the same item key and search.
    cursor: Option<String>,
}

#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub(super) struct CheckpointPage {
    checkpoints: Vec<Checkpoint>,
    next_cursor: Option<Uuid>,
}

#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub(super) struct ItemVersionPage {
    versions: Vec<ItemVersion>,
    next_cursor: Option<String>,
}

#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A retained item observation with the provider version at capture. A retired observation does not prove that an entry was removed."
)]
pub(super) struct ItemVersion {
    revision: i64,
    valid_until: Option<i64>,
    observed_at: i64,
    provider_version: Option<String>,
    write_id: Option<Uuid>,
    scan_id: Option<Uuid>,
    retired: bool,
    item: Item,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct EventQuery {
    /// Use `nextCursor` from the previous page to read older events.
    cursor: Option<Uuid>,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[schema(
    description = "Protect the current value of the named field. The field must have been observed on this item.",
    examples(json!({"field": {"kind": "rating"}, "mode": "permanent"}))
)]
pub(super) struct LockFieldRequest {
    field: Field,
    mode: LockMode,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/libraries/{library_id}/checkpoints",
            get(list_checkpoints),
        )
        .route(
            "/api/v1/libraries/{library_id}/versions",
            get(list_item_versions),
        )
        .route("/api/v1/libraries/{library_id}/items", get(list_items))
        .route(
            "/api/v1/libraries/{library_id}/items/filters",
            get(list_item_filters),
        )
        .route(
            "/api/v1/libraries/{library_id}/items/{item_key}/edits",
            post(edit_item),
        )
        .route(
            "/api/v1/libraries/{library_id}/items/{item_key}/events",
            get(list_item_events),
        )
        .route(
            "/api/v1/libraries/{library_id}/items/{item_key}/mappings",
            get(list_item_mappings),
        )
        .route(
            "/api/v1/libraries/{library_id}/items/{item_key}/identifiers",
            get(get_item_identifiers),
        )
        .route(
            "/api/v1/libraries/{library_id}/items/{item_key}/locks",
            get(list_item_locks).put(lock_field).delete(unlock_field),
        )
        .route(
            "/api/v1/libraries/{library_id}/items/{item_key}",
            get(get_item),
        )
        .route("/api/v1/libraries/{library_id}/scans", post(start_scan))
        .route(
            "/api/v1/libraries/{library_id}/scans/latest",
            get(get_latest_scan),
        )
        .route("/api/v1/libraries/{library_id}/profile", get(get_profile))
        .route(
            "/api/v1/libraries/{library_id}/identifiers",
            get(get_identifier_settings).put(update_identifier_settings),
        )
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/items",
    tag = "catalog",
    summary = "Browse a library",
    description = "Reads tracked items from the local catalog. By default you get top-level items. Use \
        `parent` to open a branch or `descendants` to search across levels.",
    params(
        ("library_id" = Uuid, Path, description = "ID of the library returned by the connection's libraries endpoint."),
        Browse
    ),
    responses(
        (status = 200, description = "A page of items in catalog order.", body = CatalogPage),
        (
            status = 400,
            description = "The filter, page size or cursor is invalid for this query.",
            body = ProviderProblem
        ),
        (status = 404, description = "The library is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn list_items(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(library): ApiPath<Uuid>,
    ApiQuery(browse): ApiQuery<Browse>,
) -> Result<Json<CatalogPage>, HttpError> {
    let page = state
        .application
        .catalog
        .store
        .browse(user.id, library, browse)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(CatalogPage::from_page(
        page,
        library,
        state.public_url(),
    )))
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/items/filters",
    tag = "catalog",
    summary = "List filters for a library",
    description = "Build a filter from the field names and operators returned here. Available metadata \
        fields depend on the items in this library.",
    params(
        ("library_id" = Uuid, Path, description = "ID of the library returned by the connection's libraries endpoint.")
    ),
    responses(
        (status = 200, description = "Filter definitions for the current catalog.", body = [CatalogFilter]),
        (status = 400, description = "The library ID is invalid.", body = ProviderProblem),
        (status = 404, description = "The library is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn list_item_filters(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(library): ApiPath<Uuid>,
) -> Result<Json<Vec<CatalogFilter>>, HttpError> {
    let fields = state
        .application
        .catalog
        .store
        .filters(user.id, library)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(fields))
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/items/{item_key}",
    tag = "catalog",
    summary = "Get a catalog item",
    description = "Reads the last stored observation without contacting the provider.",
    params(ItemPath),
    responses(
        (status = 200, description = "The item and its observed tracking state.", body = Item),
        (status = 400, description = "The library ID or item key is invalid.", body = ProviderProblem),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn get_item(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
) -> Result<Json<Item>, HttpError> {
    let key = decode_item_key(&path.item_key)?;
    let item = state
        .application
        .catalog
        .store
        .item(user.id, path.library_id, &key)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(Item::from_item(
        item,
        path.library_id,
        state.public_url(),
    )))
}

#[utoipa::path(
    post, path = "/api/v1/libraries/{library_id}/scans",
    tag = "catalog",
    summary = "Queue a library scan",
    description = "If a scan is already queued or running, Trakkin returns it instead of starting a \
        second one. Poll the latest scan for progress.",
    params(
        ("library_id" = Uuid, Path, description = "ID of the library returned by the connection's libraries endpoint.")
    ),
    responses(
        (status = 202, description = "The latest scan for this library.", body = Scan),
        (status = 400, description = "The library ID is invalid.", body = ProviderProblem),
        (status = 404, description = "The library is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn start_scan(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(library): ApiPath<Uuid>,
) -> Result<(StatusCode, Json<Scan>), HttpError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(
            state
                .application
                .catalog
                .store
                .queue(user.id, library)
                .await
                .map_err(crate::error::ApplicationError::from)?,
        ),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/scans/latest",
    tag = "catalog",
    summary = "Check the latest library scan",
    description = "A partial scan may leave items unconfirmed. Check `historyError` separately because \
        history can lag behind the item scan.",
    params(
        ("library_id" = Uuid, Path, description = "ID of the library returned by the connection's libraries endpoint.")
    ),
    responses(
        (
            status = 200,
            description = "The latest scan, or `null` if the library has never been scanned.",
            body = Option<Scan>
        ),
        (status = 400, description = "The library ID is invalid.", body = ProviderProblem),
        (status = 404, description = "The library is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn get_latest_scan(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(library): ApiPath<Uuid>,
) -> Result<Json<Option<Scan>>, HttpError> {
    Ok(Json(
        state
            .application
            .catalog
            .store
            .latest(user.id, library)
            .await
            .map_err(crate::error::ApplicationError::from)?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/profile",
    tag = "catalog",
    summary = "Get current library capabilities",
    description = "Asks the provider for its current capabilities and records the result. Match an \
        item's `capabilityProfile` to an entry in `capabilityProfiles` before editing it.",
    params(
        ("library_id" = Uuid, Path, description = "ID of the library returned by the connection's libraries endpoint.")
    ),
    responses(
        (status = 200, description = "The capabilities reported by the provider.", body = Profile),
        (status = 400, description = "The library ID is invalid.", body = ProviderProblem),
        (status = 404, description = "The library is unavailable in this workspace.", body = ProviderProblem),
        (status = 503, description = "The provider is unavailable.", body = ProviderProblem)
    )
)]
pub(super) async fn get_profile(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(library): ApiPath<Uuid>,
) -> Result<Json<Profile>, HttpError> {
    let catalog = &state.application.catalog;
    let target = catalog.target(user.id, library).await?;
    Ok(Json(catalog.profile(&target).await?))
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/identifiers",
    tag = "catalog",
    summary = "Get identifier matching settings",
    description = "Lists the namespaces among the library's alternate identifiers and the order in \
        which synchronization tries them.",
    params(
        ("library_id" = Uuid, Path, description = "ID of the library returned by the connection's libraries endpoint.")
    ),
    responses(
        (status = 200, description = "The library's identifier settings.", body = IdentifierSettings),
        (status = 400, description = "The library ID is invalid.", body = ProviderProblem),
        (status = 404, description = "The library is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn get_identifier_settings(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(library): ApiPath<Uuid>,
) -> Result<Json<IdentifierSettings>, HttpError> {
    let settings = state
        .application
        .catalog
        .store
        .identifier_settings(user.id, library)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(settings.into()))
}

#[utoipa::path(
    put, path = "/api/v1/libraries/{library_id}/identifiers",
    tag = "catalog",
    summary = "Change identifier matching settings",
    description = "Sets the namespaces synchronization tries first and the namespaces it never uses \
        when an item's own references do not connect to the other libraries.",
    params(
        ("library_id" = Uuid, Path, description = "ID of the library returned by the connection's libraries endpoint.")
    ),
    request_body = UpdateIdentifierSettingsRequest,
    responses(
        (status = 200, description = "The library's updated identifier settings.", body = IdentifierSettings),
        (status = 400, description = "A namespace is invalid or listed twice.", body = ProviderProblem),
        (status = 404, description = "The library is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn update_identifier_settings(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(library): ApiPath<Uuid>,
    JsonBody(settings): JsonBody<UpdateIdentifierSettingsRequest>,
) -> Result<Json<IdentifierSettings>, HttpError> {
    let mut seen = std::collections::BTreeSet::new();
    for (path, namespaces) in [
        ("preferred", &settings.preferred),
        ("ignored", &settings.ignored),
    ] {
        if namespaces.len() > 64
            || namespaces
                .iter()
                .any(|namespace| !Namespace::is_valid(namespace) || !seen.insert(namespace))
        {
            return Err(HttpError::invalid_field(
                path,
                "invalid_namespace",
                "namespaces must be valid and listed once",
            ));
        }
    }
    let store = &state.application.catalog.store;
    let precedence = IdentifierPrecedence {
        preferred: settings.preferred,
        ignored: settings.ignored.into_iter().collect(),
    };
    store
        .set_identifier_precedence(user.id, library, &precedence)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    let settings = store
        .identifier_settings(user.id, library)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(settings.into()))
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/items/{item_key}/identifiers",
    tag = "catalog",
    summary = "Get the identifiers of a catalog item",
    description = "Lists the item's own references and its alternates in the order synchronization \
        tries them, and whether active mappings use each one.",
    params(ItemPath),
    responses(
        (status = 200, description = "The item's identifiers.", body = ItemIdentifiers),
        (status = 400, description = "The library ID or item key is invalid.", body = ProviderProblem),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn get_item_identifiers(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
) -> Result<Json<ItemIdentifiers>, HttpError> {
    let key = decode_item_key(&path.item_key)?;
    let store = &state.application.catalog.store;
    let item = store
        .item(user.id, path.library_id, &key)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    let precedence = store
        .identifier_precedence(user.id, path.library_id)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    let located = |addresses: Vec<&ContentAddress>| {
        addresses
            .into_iter()
            .filter_map(|address| {
                Some((address.location().to_owned(), address.root()?.into_owned()))
            })
            .collect::<Vec<_>>()
    };
    let own = located(
        item.addresses
            .iter()
            .filter(|address| matches!(address, ContentAddress::Reference { .. }))
            .collect(),
    );
    let alternates = located(
        precedence
            .rank(&item.alternates)
            .into_iter()
            .filter(|address| !matches!(address, ContentAddress::Counter(_)))
            .collect(),
    );
    let roots = own
        .iter()
        .chain(&alternates)
        .map(|(_, root)| root.clone())
        .collect::<Vec<_>>();
    let mapped = state.application.mappings.mapped(&roots).await?;
    let identifiers = |located: Vec<(String, String)>| {
        located
            .into_iter()
            .map(|(address, root)| ItemIdentifier {
                mapped: mapped.contains(&root),
                address,
                root,
            })
            .collect()
    };
    Ok(Json(ItemIdentifiers {
        own: identifiers(own),
        alternates: identifiers(alternates),
    }))
}

#[utoipa::path(
    post, path = "/api/v1/libraries/{library_id}/items/{item_key}/edits",
    tag = "catalog",
    summary = "Queue an edit to a tracked item",
    description = "Send only the fields to change. A `null` value requests a clear. Follow the returned \
        run to check whether the provider applied the edit.",
    params(ItemPath),
    request_body = Edit,
    responses(
        (status = 201, description = "The run created for this edit.", body = RunDetail),
        (
            status = 400,
            description = "The edit contains invalid, duplicate or unwritable fields.",
            body = ProviderProblem
        ),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ProviderProblem),
        (status = 409, description = "The item or its synchronization inputs changed.", body = ProviderProblem)
    )
)]
pub(super) async fn edit_item(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
    JsonBody(edit): JsonBody<Edit>,
) -> Result<(StatusCode, Json<RunDetail>), HttpError> {
    let key = decode_item_key(&path.item_key)?;
    Ok((
        StatusCode::CREATED,
        Json(RunDetail::from_run(
            state
                .application
                .sync
                .edit(user.id, path.library_id, &key, edit)
                .await?,
            state.public_url(),
        )),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/items/{item_key}/events",
    tag = "catalog",
    summary = "Read an item's history",
    description = "Returns stored occurrences, newest first. Use the page cursor rather than a \
        timestamp because several events can share a time.",
    params(ItemPath, EventQuery),
    responses(
        (status = 200, description = "Up to 50 occurrences and a cursor for older events.", body = EventPage),
        (status = 400, description = "The library ID or item key is invalid.", body = ProviderProblem),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn list_item_events(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
    ApiQuery(query): ApiQuery<EventQuery>,
) -> Result<Json<EventPage>, HttpError> {
    let key = decode_item_key(&path.item_key)?;
    Ok(Json(
        state
            .application
            .catalog
            .store
            .events(user.id, path.library_id, &key, query.cursor)
            .await
            .map_err(crate::error::ApplicationError::from)?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/items/{item_key}/mappings",
    tag = "catalog",
    summary = "Find mappings for an item",
    description = "Looks up the item's content addresses in the current mapping sources. Use the \
        returned mapping IDs to inspect the corresponding records.",
    params(ItemPath),
    responses(
        (status = 200, description = "Mapping claims grouped by content address.", body = [ItemMapping]),
        (status = 400, description = "The library ID or item key is invalid.", body = ProviderProblem),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn list_item_mappings(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
) -> Result<Json<Vec<ItemMapping>>, HttpError> {
    let key = decode_item_key(&path.item_key)?;
    let item = state
        .application
        .catalog
        .store
        .item(user.id, path.library_id, &key)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    let mappings = state
        .application
        .mappings
        .resolve_units(ResolveMappingUnits {
            expected_fingerprint: None,
            unit_keys: item.address_roots().into_iter().collect(),
        })
        .await?;
    Ok(Json(mappings.units))
}

#[utoipa::path(
    put, path = "/api/v1/libraries/{library_id}/items/{item_key}/locks",
    tag = "catalog",
    summary = "Lock an observed field",
    description = "Protects the current value from synchronization. A temporary lock requires a single, \
        unambiguous value from the library policies.",
    params(ItemPath),
    request_body = LockFieldRequest,
    responses(
        (status = 200, description = "The lock and its library baseline, if applicable.", body = Lock),
        (
            status = 400,
            description = "The field has no observation or the baseline is ambiguous.",
            body = ProviderProblem
        ),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ProviderProblem),
        (status = 409, description = "The field changed before the lock could be saved.", body = ProviderProblem)
    )
)]
pub(super) async fn lock_field(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
    JsonBody(lock): JsonBody<LockFieldRequest>,
) -> Result<Json<Lock>, HttpError> {
    let key = decode_item_key(&path.item_key)?;
    Ok(Json(
        state
            .application
            .sync
            .put_lock(user.id, path.library_id, &key, lock.mode, lock.field)
            .await?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/items/{item_key}/locks",
    tag = "catalog",
    summary = "List locks on an item",
    description = "Locks follow the provider account and library, even if another connection reaches \
        the same catalog.",
    params(ItemPath),
    responses(
        (status = 200, description = "The current locks for this item.", body = [Lock]),
        (status = 400, description = "The library ID or item key is invalid.", body = ProviderProblem),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn list_item_locks(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
) -> Result<Json<Vec<Lock>>, HttpError> {
    let key = decode_item_key(&path.item_key)?;
    state
        .application
        .catalog
        .store
        .require_ownership(user.id, path.library_id)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(
        state
            .application
            .sync
            .store
            .locks(path.library_id, &key)
            .await
            .map_err(crate::error::ApplicationError::from)?,
    ))
}

#[utoipa::path(
    delete, path = "/api/v1/libraries/{library_id}/items/{item_key}/locks",
    tag = "catalog",
    summary = "Unlock a field",
    description = "Specify the field in the request body. Removing a lock does not itself send a write \
        to the provider.",
    params(ItemPath),
    request_body = Field,
    responses(
        (status = 204, description = "The field is no longer locked."),
        (status = 400, description = "The library ID or item key is invalid.", body = ProviderProblem),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn unlock_field(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
    JsonBody(field): JsonBody<Field>,
) -> Result<StatusCode, HttpError> {
    let key = decode_item_key(&path.item_key)?;
    state
        .application
        .catalog
        .store
        .require_ownership(user.id, path.library_id)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    state
        .application
        .sync
        .store
        .unlock(path.library_id, &key, &field)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) fn decode_item_key(value: &str) -> Result<String, HttpError> {
    hex::decode(value)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .ok_or_else(|| {
            HttpError::invalid_field(
                "itemKey",
                "invalid_key",
                "item key must be hexadecimal UTF-8",
            )
        })
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/checkpoints",
    tag = "catalog",
    summary = "List library checkpoints",
    description = "Returns checkpoints newest first. Pass `nextCursor` as `cursor` to continue.",
    params(
        ("library_id" = Uuid, Path, description = "Library ID."),
        CheckpointQuery
    ),
    responses(
        (status = 200, description = "Saved checkpoints.", body = CheckpointPage),
        (status = 400, description = "Invalid library ID or cursor.", body = ProviderProblem)
    )
)]
pub(super) async fn list_checkpoints(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(library): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<CheckpointQuery>,
) -> Result<Json<CheckpointPage>, HttpError> {
    let limit = query.limit.unwrap_or(25).clamp(1, 100);
    let mut checkpoints = state
        .application
        .catalog
        .store
        .checkpoints(user.id, library, query.cursor, i64::from(limit) + 1)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    let next_cursor = super::next_cursor(&mut checkpoints, limit, |row| row.id);
    Ok(Json(CheckpointPage {
        checkpoints,
        next_cursor,
    }))
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/versions",
    tag = "catalog",
    summary = "List item versions or retained entries",
    description = "Returns older revisions of one item. Omit the key to search removed entries or all retained titles in an unavailable library.",
    params(
        ("library_id" = Uuid, Path, description = "Library ID."),
        VersionQuery
    ),
    responses(
        (status = 200, description = "Saved item states.", body = ItemVersionPage),
        (status = 400, description = "Invalid library ID or cursor.", body = ProviderProblem)
    )
)]
pub(super) async fn list_item_versions(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(library): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<VersionQuery>,
) -> Result<Json<ItemVersionPage>, HttpError> {
    let limit = query.limit.unwrap_or(25).clamp(1, 100);
    let fetch = i64::from(limit) + 1;
    let store = &state.application.catalog.store;
    let mut rows = match &query.key {
        Some(key) => {
            let revision = query
                .cursor
                .as_deref()
                .map(str::parse)
                .transpose()
                .map_err(|_| HttpError::invalid_request("Invalid revision cursor."))?;
            store.versions(user.id, library, key, revision, fetch).await
        }
        None => {
            store
                .retained_entries(
                    user.id,
                    library,
                    query.search.as_deref().unwrap_or_default(),
                    query.cursor.as_deref().unwrap_or_default(),
                    fetch,
                )
                .await
        }
    }
    .map_err(crate::error::ApplicationError::from)?;
    let next_cursor = super::next_cursor(&mut rows, limit, |row| match query.key {
        Some(_) => row.valid_from.to_string(),
        None => row.document.key.clone(),
    });
    let versions = rows
        .into_iter()
        .map(|v| ItemVersion {
            revision: v.valid_from,
            valid_until: v.valid_until,
            observed_at: v.observed_at,
            provider_version: v.provider_version,
            write_id: v.write_id,
            scan_id: v.scan_id,
            retired: v.retired,
            item: Item::from_item(v.document, library, state.public_url()),
        })
        .collect();
    Ok(Json(ItemVersionPage {
        versions,
        next_cursor,
    }))
}
