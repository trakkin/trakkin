use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{Path, State, rejection::PathRejection},
    http::{
        HeaderValue, StatusCode,
        header::{CONTENT_LENGTH, CONTENT_TYPE, ETAG},
    },
    response::Response,
    routing::{get, post},
};
use serde::Deserialize;
use trakkin_provider_sdk::Namespace;
use utoipa::openapi::schema::{KnownFormat, ObjectBuilder, SchemaFormat, Type};
use uuid::Uuid;

use crate::{
    http::{
        dto::{
            catalog::{
                EventPage, IdentifierSettings, Item, ItemIdentifier, ItemIdentifiers, Page, Profile,
            },
            sync::{Edit, Lock, RunDetail},
        },
        error::{ApiPath, ApiQuery, ErrorResponse, HttpError, JsonBody},
        state::HttpState,
    },
    models::{
        auth::User,
        catalog::{BinaryAssetKey, ContentAddress, Field, IdentifierPrecedence, ProviderItemKey},
        mappings::{ItemMapping, ResolveMappingUnits},
        sync::LockMode,
    },
    services::assets::{ReadDirectoryArtwork, ReadItemArtwork},
    storage::catalog::{Browse, CatalogFilter, Scan},
};

struct BinaryAssetBody;

#[derive(Deserialize)]
pub(in crate::http) struct DirectoryArtworkPath {
    source_id: Uuid,
    scope: String,
    asset_namespace: String,
    asset_value: String,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ItemPath {
    #[doc = "Library that contains the item."]
    source_id: Uuid,
    #[doc = "Hex-encoded UTF-8 item key. For example, `42` becomes `3432`."]
    key: String,
}

#[derive(Deserialize)]
pub(in crate::http) struct BinaryAssetPath {
    source_id: Uuid,
    provider_item_value: String,
    asset_namespace: String,
    asset_value: String,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Namespaces to try first, in order, and namespaces never used for matching."
)]
pub(super) struct SetIdentifierSettings {
    preferred: Vec<String>,
    ignored: Vec<String>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct CheckpointQuery {
    #[doc = "ID of the last checkpoint on the previous page."]
    cursor: Option<Uuid>,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct VersionQuery {
    #[doc = "Original item key. Omit to search retained titles."]
    key: Option<String>,
    #[doc = "Return versions older than this revision."]
    before: Option<i64>,
    #[doc = "Text in the last tracked title."]
    search: Option<String>,
    #[doc = "Last item key on the previous page."]
    after: Option<String>,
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
    #[doc = "Use `nextCursor` from the previous page to read older events."]
    before: Option<Uuid>,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[schema(
    description = "Protect the current value of the named field. The field must have been observed on this item.",
    examples(json!({"field": {"kind": "rating"}, "mode": "permanent"}))
)]
pub(super) struct SetLock {
    field: Field,
    mode: LockMode,
}

impl utoipa::PartialSchema for BinaryAssetBody {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        ObjectBuilder::new()
            .schema_type(Type::String)
            .description(Some(
                "Raw artwork bytes. Read `Content-Type` to determine the image format.",
            ))
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary)))
            .into()
    }
}

impl utoipa::ToSchema for BinaryAssetBody {}

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/sources/{source_id}/artwork/{scope}/{asset_namespace}/{asset_value}",
            get(get_directory_artwork),
        )
        .route("/api/v1/sources/{source_id}/checkpoints", get(checkpoints))
        .route("/api/v1/sources/{source_id}/versions", get(versions))
        .route("/api/v1/sources/{source_id}/items", get(get_catalog))
        .route("/api/v1/sources/{source_id}/items/filters", get(catalog_filters))
        .route("/api/v1/sources/{source_id}/items/{key}/edits", post(edit_item))
        .route("/api/v1/sources/{source_id}/items/{key}/events", get(item_events))
        .route("/api/v1/sources/{source_id}/items/{key}/mappings", get(item_mappings))
        .route("/api/v1/sources/{source_id}/items/{key}/identifiers", get(item_identifiers))
        .route(
            "/api/v1/sources/{source_id}/items/{key}/locks",
            get(item_locks).put(set_lock).delete(remove_lock),
        )
        .route("/api/v1/sources/{source_id}/items/{key}", get(get_item))
        .route(
            "/api/v1/sources/{source_id}/items/{provider_item_value}/artwork/{asset_namespace}/{asset_value}",
            get(get_binary_asset),
        )
        .route("/api/v1/sources/{source_id}/scans", post(start_scan))
        .route("/api/v1/sources/{source_id}/scans/latest", get(latest_scan))
        .route("/api/v1/sources/{source_id}/profile", get(profile))
        .route(
            "/api/v1/sources/{source_id}/identifiers",
            get(identifier_settings).put(set_identifier_settings),
        )
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/items",
    tag = "catalog",
    summary = "Browse a library",
    description = "Reads tracked items from the local catalog. By default you get top-level items. Use \
        `parent` to open a branch or `descendants` to search across levels.",
    params(
        ("source_id" = Uuid, Path, description = "ID of the library returned by the connection's sources endpoint."),
        Browse
    ),
    responses(
        (status = 200, description = "A page of items in catalog order.", body = Page),
        (
            status = 400,
            description = "The filter, page size or cursor is invalid for this query.",
            body = ErrorResponse
        ),
        (status = 404, description = "The library is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn get_catalog(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(source): ApiPath<Uuid>,
    ApiQuery(browse): ApiQuery<Browse>,
) -> Result<Json<Page>, HttpError> {
    let page = state
        .application
        .catalog
        .store
        .browse(user.id, source, browse)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(page.into()))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/items/filters",
    tag = "catalog",
    summary = "List filters for a library",
    description = "Build a filter from the field names and operators returned here. Available metadata \
        fields depend on the items in this library.",
    params(
        ("source_id" = Uuid, Path, description = "ID of the library returned by the connection's sources endpoint.")
    ),
    responses(
        (status = 200, description = "Filter definitions for the current catalog.", body = [CatalogFilter]),
        (status = 400, description = "The library ID is invalid.", body = ErrorResponse),
        (status = 404, description = "The library is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn catalog_filters(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(source): ApiPath<Uuid>,
) -> Result<Json<Vec<CatalogFilter>>, HttpError> {
    let fields = state
        .application
        .catalog
        .store
        .filters(user.id, source)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(fields))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/items/{key}",
    tag = "catalog",
    summary = "Get a catalog item",
    description = "Reads the last stored observation without contacting the provider.",
    params(ItemPath),
    responses(
        (status = 200, description = "The item and its observed tracking state.", body = Item),
        (status = 400, description = "The source ID or item key is invalid.", body = ErrorResponse),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn get_item(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
) -> Result<Json<Item>, HttpError> {
    let key = decode_hex_namespace(&path.key, "itemKey")?;
    let item = state
        .application
        .catalog
        .store
        .item(user.id, path.source_id, &key)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(item.into()))
}

#[utoipa::path(
    post, path = "/api/v1/sources/{source_id}/scans",
    tag = "catalog",
    summary = "Queue a library scan",
    description = "If a scan is already queued or running, Trakkin returns it instead of starting a \
        second one. Poll the latest scan for progress.",
    params(
        ("source_id" = Uuid, Path, description = "ID of the library returned by the connection's sources endpoint.")
    ),
    responses(
        (status = 200, description = "The latest scan for this library.", body = Scan),
        (status = 400, description = "The library ID is invalid.", body = ErrorResponse),
        (status = 404, description = "The library is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn start_scan(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(source): ApiPath<Uuid>,
) -> Result<Json<Scan>, HttpError> {
    Ok(Json(
        state
            .application
            .catalog
            .store
            .queue(user.id, source)
            .await
            .map_err(crate::error::ApplicationError::from)?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/scans/latest",
    tag = "catalog",
    summary = "Check the latest library scan",
    description = "A partial scan may leave items unconfirmed. Check `historyError` separately because \
        history can lag behind the item scan.",
    params(
        ("source_id" = Uuid, Path, description = "ID of the library returned by the connection's sources endpoint.")
    ),
    responses(
        (
            status = 200,
            description = "The latest scan, or `null` if the library has never been scanned.",
            body = Option<Scan>
        ),
        (status = 400, description = "The library ID is invalid.", body = ErrorResponse),
        (status = 404, description = "The library is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn latest_scan(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(source): ApiPath<Uuid>,
) -> Result<Json<Option<Scan>>, HttpError> {
    Ok(Json(
        state
            .application
            .catalog
            .store
            .latest(user.id, source)
            .await
            .map_err(crate::error::ApplicationError::from)?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/profile",
    tag = "catalog",
    summary = "Get current library capabilities",
    description = "Asks the provider for its current capabilities and records the result. Match an \
        item's `capabilityProfile` to an entry in `capabilityProfiles` before editing it.",
    params(
        ("source_id" = Uuid, Path, description = "ID of the library returned by the connection's sources endpoint.")
    ),
    responses(
        (status = 200, description = "The capabilities reported by the provider.", body = Profile),
        (status = 400, description = "The library ID is invalid.", body = ErrorResponse),
        (status = 404, description = "The library is unavailable in this workspace.", body = ErrorResponse),
        (status = 503, description = "The provider is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn profile(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(source): ApiPath<Uuid>,
) -> Result<Json<Profile>, HttpError> {
    let catalog = &state.application.catalog;
    let target = catalog.target(user.id, source).await?;
    Ok(Json(catalog.profile(&target).await?.into()))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/identifiers",
    tag = "catalog",
    summary = "Get identifier matching settings",
    description = "Lists the namespaces among the library's alternate identifiers and the order in \
        which synchronization tries them.",
    params(
        ("source_id" = Uuid, Path, description = "ID of the library returned by the connection's sources endpoint.")
    ),
    responses(
        (status = 200, description = "The library's identifier settings.", body = IdentifierSettings),
        (status = 400, description = "The library ID is invalid.", body = ErrorResponse),
        (status = 404, description = "The library is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn identifier_settings(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(source): ApiPath<Uuid>,
) -> Result<Json<IdentifierSettings>, HttpError> {
    let settings = state
        .application
        .catalog
        .store
        .identifier_settings(user.id, source)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(settings.into()))
}

#[utoipa::path(
    put, path = "/api/v1/sources/{source_id}/identifiers",
    tag = "catalog",
    summary = "Change identifier matching settings",
    description = "Sets the namespaces synchronization tries first and the namespaces it never uses \
        when an item's own references do not connect to the other libraries.",
    params(
        ("source_id" = Uuid, Path, description = "ID of the library returned by the connection's sources endpoint.")
    ),
    request_body = SetIdentifierSettings,
    responses(
        (status = 200, description = "The library's updated identifier settings.", body = IdentifierSettings),
        (status = 400, description = "A namespace is invalid or listed twice.", body = ErrorResponse),
        (status = 404, description = "The library is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn set_identifier_settings(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(source): ApiPath<Uuid>,
    JsonBody(settings): JsonBody<SetIdentifierSettings>,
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
        .set_identifier_precedence(user.id, source, &precedence)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    let settings = store
        .identifier_settings(user.id, source)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(settings.into()))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/items/{key}/identifiers",
    tag = "catalog",
    summary = "Get the identifiers of a catalog item",
    description = "Lists the item's own references and its alternates in the order synchronization \
        tries them, and whether active mappings use each one.",
    params(ItemPath),
    responses(
        (status = 200, description = "The item's identifiers.", body = ItemIdentifiers),
        (status = 400, description = "The source ID or item key is invalid.", body = ErrorResponse),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn item_identifiers(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
) -> Result<Json<ItemIdentifiers>, HttpError> {
    let key = decode_hex_namespace(&path.key, "itemKey")?;
    let store = &state.application.catalog.store;
    let item = store
        .item(user.id, path.source_id, &key)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    let precedence = store
        .identifier_precedence(user.id, path.source_id)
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
    post, path = "/api/v1/sources/{source_id}/items/{key}/edits",
    tag = "catalog",
    summary = "Queue an edit to a tracked item",
    description = "Send only the fields to change. A `null` value requests a clear. Follow the returned \
        run to check whether the provider applied the edit.",
    params(ItemPath),
    request_body = Edit,
    responses(
        (status = 200, description = "The run created for this edit.", body = RunDetail),
        (
            status = 400,
            description = "The edit contains invalid, duplicate or unwritable fields.",
            body = ErrorResponse
        ),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ErrorResponse),
        (status = 409, description = "The item or its synchronization inputs changed.", body = ErrorResponse)
    )
)]
pub(super) async fn edit_item(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
    JsonBody(edit): JsonBody<Edit>,
) -> Result<Json<RunDetail>, HttpError> {
    let key = decode_hex_namespace(&path.key, "itemKey")?;
    Ok(Json(
        state
            .application
            .sync
            .edit(user.id, path.source_id, &key, edit.into())
            .await?
            .into(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/items/{key}/events",
    tag = "catalog",
    summary = "Read an item's history",
    description = "Returns stored occurrences, newest first. Use the page cursor rather than a \
        timestamp because several events can share a time.",
    params(ItemPath, EventQuery),
    responses(
        (status = 200, description = "Up to 50 occurrences and a cursor for older events.", body = EventPage),
        (status = 400, description = "The source ID or item key is invalid.", body = ErrorResponse),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn item_events(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
    ApiQuery(query): ApiQuery<EventQuery>,
) -> Result<Json<EventPage>, HttpError> {
    let key = decode_hex_namespace(&path.key, "itemKey")?;
    Ok(Json(
        state
            .application
            .catalog
            .store
            .events(user.id, path.source_id, &key, query.before)
            .await
            .map_err(crate::error::ApplicationError::from)?
            .into(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/items/{key}/mappings",
    tag = "catalog",
    summary = "Find mappings for an item",
    description = "Looks up the item's content addresses in the current mapping sources. Use the \
        returned claim IDs to inspect the corresponding records.",
    params(ItemPath),
    responses(
        (status = 200, description = "Mapping claims grouped by content address.", body = [ItemMapping]),
        (status = 400, description = "The source ID or item key is invalid.", body = ErrorResponse),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn item_mappings(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
) -> Result<Json<Vec<ItemMapping>>, HttpError> {
    let key = decode_hex_namespace(&path.key, "itemKey")?;
    let item = state
        .application
        .catalog
        .store
        .item(user.id, path.source_id, &key)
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
    put, path = "/api/v1/sources/{source_id}/items/{key}/locks",
    tag = "catalog",
    summary = "Lock an observed field",
    description = "Protects the current value from synchronization. A temporary lock requires a single, \
        unambiguous value from the source policies.",
    params(ItemPath),
    request_body = SetLock,
    responses(
        (status = 200, description = "The lock and its source baseline, if applicable.", body = Lock),
        (
            status = 400,
            description = "The field has no observation or the baseline is ambiguous.",
            body = ErrorResponse
        ),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ErrorResponse),
        (status = 409, description = "The field changed before the lock could be saved.", body = ErrorResponse)
    )
)]
pub(super) async fn set_lock(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
    JsonBody(lock): JsonBody<SetLock>,
) -> Result<Json<Lock>, HttpError> {
    let key = decode_hex_namespace(&path.key, "itemKey")?;
    Ok(Json(
        state
            .application
            .sync
            .put_lock(user.id, path.source_id, &key, lock.mode, lock.field)
            .await?
            .into(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/items/{key}/locks",
    tag = "catalog",
    summary = "List locks on an item",
    description = "Locks follow the provider account and library, even if another connection reaches \
        the same catalog.",
    params(ItemPath),
    responses(
        (status = 200, description = "The current locks for this item.", body = [Lock]),
        (status = 400, description = "The source ID or item key is invalid.", body = ErrorResponse),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn item_locks(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
) -> Result<Json<Vec<Lock>>, HttpError> {
    let key = decode_hex_namespace(&path.key, "itemKey")?;
    state
        .application
        .catalog
        .store
        .owns(user.id, path.source_id)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(
        state
            .application
            .sync
            .store
            .locks(path.source_id, &key)
            .await
            .map_err(crate::error::ApplicationError::from)?
            .into_iter()
            .map(Into::into)
            .collect(),
    ))
}

#[utoipa::path(
    delete, path = "/api/v1/sources/{source_id}/items/{key}/locks",
    tag = "catalog",
    summary = "Unlock a field",
    description = "Specify the field in the request body. Removing a lock does not itself send a write \
        to the provider.",
    params(ItemPath),
    request_body = Field,
    responses(
        (status = 204, description = "The field is no longer locked."),
        (status = 400, description = "The source ID or item key is invalid.", body = ErrorResponse),
        (status = 404, description = "The library or item is unavailable in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn remove_lock(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ItemPath>,
    JsonBody(field): JsonBody<Field>,
) -> Result<StatusCode, HttpError> {
    let key = decode_hex_namespace(&path.key, "itemKey")?;
    state
        .application
        .catalog
        .store
        .owns(user.id, path.source_id)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    state
        .application
        .sync
        .store
        .unlock(path.source_id, &key, &field)
        .await
        .map_err(crate::error::ApplicationError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/artwork/{scope}/{asset_namespace}/{asset_value}",
    tag = "catalog",
    summary = "Fetch source or connection artwork",
    description = "Use the `href` on the artwork reference returned by source discovery. The response \
        contains the original bytes.",
    params(
        ("source_id" = Uuid, Path, description = "ID of the library returned by the connection's sources endpoint."),
        ("scope" = String, Path, description = "Use `source` for library artwork or `connection` for the connection icon."),
        ("asset_namespace" = String, Path, description = "UTF-8 asset namespace encoded as hex."),
        ("asset_value" = String, Path, description = "Asset key bytes encoded as hex.")
    ),
    responses(
        (
            status = 200,
            description = "Artwork in the media type reported by the provider.",
            body = BinaryAssetBody,
            content_type = "*/*"
        ),
        (status = 400, description = "The scope or encoded asset key is invalid.", body = ErrorResponse),
        (status = 404, description = "The source or artwork was not found.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn get_directory_artwork(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<DirectoryArtworkPath>,
) -> Result<Response, HttpError> {
    let connection = match path.scope.as_str() {
        "connection" => true,
        "source" => false,
        _ => return Err(HttpError::invalid_request("artwork scope is invalid")),
    };
    let asset_key = BinaryAssetKey::new(
        decode_hex_namespace(&path.asset_namespace, "assetNamespace")?,
        decode_hex_value(&path.asset_value, "assetValue")?,
    )
    .map_err(|_| invalid_binary_asset_key("assetValue"))?;
    let asset = state
        .application
        .binary_assets
        .read_directory_artwork(ReadDirectoryArtwork {
            user_id: user.id,
            source_id: path.source_id,
            connection,
            asset_key,
        })
        .await?;
    binary_asset_http_response(asset)
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/items/{provider_item_value}/artwork/{asset_namespace}/{asset_value}",
    tag = "catalog",
    summary = "Fetch item artwork",
    description = "Use the item key and the namespace and key from its artwork entry. Encode each path \
        component as hex, except for the source UUID.",
    params(
        ("source_id" = Uuid, Path, description = "ID of the library returned by the connection's sources endpoint."),
        ("provider_item_value" = String, Path, description = "Provider item key bytes encoded as hex."),
        ("asset_namespace" = String, Path, description = "UTF-8 asset namespace encoded as hex."),
        ("asset_value" = String, Path, description = "Asset key bytes encoded as hex.")
    ),
    responses(
        (
            status = 200,
            description = "The artwork bytes.",
            body = BinaryAssetBody,
            content_type = "*/*",
            headers(
                ("content-type" = String, description = "Provider-declared binary asset content type"),
                ("content-length" = String, description = "Complete binary asset length"),
                ("cache-control" = String, description = "Private artwork is not cached"),
                ("etag" = String, description = "Quoted SHA-256 digest"),
                ("x-content-type-options" = String, description = "Always nosniff")
            )
        ),
        (status = 400, description = "The item key or asset key is invalid.", body = ErrorResponse),
        (status = 404, description = "The item or artwork was not found.", body = ErrorResponse),
        (status = 409, description = "The connection cannot serve artwork right now.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not serve the artwork.", body = ErrorResponse),
        (status = 502, description = "The provider returned invalid artwork.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn get_binary_asset(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<BinaryAssetPath>, PathRejection>,
) -> Result<Response, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let provider_item_key = ProviderItemKey::new(
        "item",
        decode_hex_value(&path.provider_item_value, "providerItemValue")?,
    )
    .map_err(|_| invalid_binary_asset_key("providerItemValue"))?;
    let asset_key = BinaryAssetKey::new(
        decode_hex_namespace(&path.asset_namespace, "assetNamespace")?,
        decode_hex_value(&path.asset_value, "assetValue")?,
    )
    .map_err(|_| invalid_binary_asset_key("assetValue"))?;
    let asset = state
        .application
        .binary_assets
        .read_item_artwork(ReadItemArtwork {
            user_id: user.id,
            source_id: path.source_id,
            provider_item_key,
            asset_key,
        })
        .await?;
    binary_asset_http_response(asset)
}

fn decode_hex_namespace(value: &str, path: &str) -> Result<String, HttpError> {
    let bytes = decode_hex_value(value, path)?;
    String::from_utf8(bytes).map_err(|_| {
        HttpError::invalid_field(
            path,
            "invalid_namespace",
            "key namespace must be hexadecimal UTF-8",
        )
    })
}

fn decode_hex_value(value: &str, path: &str) -> Result<Vec<u8>, HttpError> {
    hex::decode(value)
        .map_err(|_| HttpError::invalid_field(path, "invalid_hex", "key part must be hexadecimal"))
}

fn invalid_binary_asset_key(path: &str) -> HttpError {
    HttpError::invalid_field(
        path,
        "invalid_key",
        "binary asset key parts must not be empty",
    )
}

fn binary_asset_http_response(
    asset: crate::adapters::contract::AdapterBinaryAsset,
) -> Result<Response, HttpError> {
    let mut response = Response::new(Body::from(asset.content));
    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        binary_asset_header(&asset.content_type, "binary asset content type is invalid")?,
    );
    headers.insert(
        CONTENT_LENGTH,
        binary_asset_header(
            &asset.full_length.to_string(),
            "binary asset length is invalid",
        )?,
    );
    headers.insert(
        "content-security-policy",
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    headers.insert(
        ETAG,
        binary_asset_header(
            &format!("\"{}\"", hex::encode(asset.sha256_digest)),
            "binary asset digest is invalid",
        )?,
    );
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

fn binary_asset_header(value: &str, message: &'static str) -> Result<HeaderValue, HttpError> {
    HeaderValue::from_str(value).map_err(|_| HttpError::invalid_provider_data(message))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/checkpoints",
    tag = "catalog",
    summary = "List library checkpoints",
    description = "Returns up to 25 checkpoints, newest first. Pass the last ID as cursor to continue.",
    params(
        ("source_id" = Uuid, Path, description = "Library ID."),
        CheckpointQuery
    ),
    responses(
        (status = 200, description = "Saved checkpoints.", body = [crate::storage::catalog::Checkpoint]),
        (status = 400, description = "Invalid library ID or cursor.", body = ErrorResponse)
    )
)]
pub(super) async fn checkpoints(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(source): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<CheckpointQuery>,
) -> Result<Json<Vec<crate::storage::catalog::Checkpoint>>, HttpError> {
    Ok(Json(
        state
            .application
            .catalog
            .store
            .checkpoints(user.id, source, query.cursor, 25)
            .await
            .map_err(crate::error::ApplicationError::from)?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/sources/{source_id}/versions",
    tag = "catalog",
    summary = "List item versions or retained entries",
    description = "Returns up to 25 versions before a revision. Omit the key to search removed entries or all retained titles in an unavailable library. Pass the last key as after.",
    params(
        ("source_id" = Uuid, Path, description = "Library ID."),
        VersionQuery
    ),
    responses(
        (status = 200, description = "Saved item states.", body = [ItemVersion]),
        (status = 400, description = "Invalid library ID or cursor.", body = ErrorResponse)
    )
)]
pub(super) async fn versions(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(source): ApiPath<Uuid>,
    ApiQuery(query): ApiQuery<VersionQuery>,
) -> Result<Json<Vec<ItemVersion>>, HttpError> {
    let store = &state.application.catalog.store;
    let rows = match query.key {
        Some(key) => {
            store
                .versions(user.id, source, &key, query.before, 25)
                .await
        }
        None => {
            store
                .retained_entries(
                    user.id,
                    source,
                    query.search.as_deref().unwrap_or_default(),
                    query.after.as_deref().unwrap_or_default(),
                    25,
                )
                .await
        }
    }
    .map_err(crate::error::ApplicationError::from)?;
    Ok(Json(
        rows.into_iter()
            .map(|v| ItemVersion {
                revision: v.valid_from,
                valid_until: v.valid_until,
                observed_at: v.observed_at,
                provider_version: v.provider_version,
                write_id: v.write_id,
                scan_id: v.scan_id,
                retired: v.retired,
                item: v.document.into(),
            })
            .collect(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::contract::AdapterBinaryAsset;

    #[tokio::test]
    async fn binary_asset_response_preserves_non_utf8_bytes() {
        let content: Vec<u8> = (0..=255).collect();
        let response = binary_asset_http_response(AdapterBinaryAsset {
            full_length: content.len() as u64,
            content: content.clone(),
            content_type: "image/png".into(),
            sha256_digest: vec![0; 32],
            cache_control: "no-store".into(),
        })
        .unwrap_or_else(|_| panic!("binary asset should be returned"));
        assert_eq!(response.headers()[CONTENT_LENGTH], "256");
        assert_eq!(response.headers()[CONTENT_TYPE], "image/png");
        let body = axum::body::to_bytes(response.into_body(), content.len())
            .await
            .unwrap();
        assert_eq!(body.as_ref(), content);
    }
}
