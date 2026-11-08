use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use serde::Deserialize;
use trakkin_provider_sdk::Namespace;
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
        catalog::{ContentAddress, Field, IdentifierPrecedence},
        mappings::{ItemMapping, ResolveMappingUnits},
        sync::LockMode,
    },
    storage::catalog::{Browse, Scan},
};

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ItemPath {
    #[doc = "Library that contains the item."]
    source_id: Uuid,
    #[doc = "Hex-encoded UTF-8 item key. For example, `42` becomes `3432`."]
    key: String,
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

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/sources/{source_id}/items", get(get_catalog))
        .route(
            "/api/v1/sources/{source_id}/items/{key}/edits",
            post(edit_item),
        )
        .route(
            "/api/v1/sources/{source_id}/items/{key}/events",
            get(item_events),
        )
        .route(
            "/api/v1/sources/{source_id}/items/{key}/mappings",
            get(item_mappings),
        )
        .route(
            "/api/v1/sources/{source_id}/items/{key}/identifiers",
            get(item_identifiers),
        )
        .route(
            "/api/v1/sources/{source_id}/items/{key}/locks",
            get(item_locks).put(set_lock).delete(remove_lock),
        )
        .route("/api/v1/sources/{source_id}/items/{key}", get(get_item))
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
            description = "The search, page size or cursor is invalid for this query.",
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

fn decode_hex_namespace(value: &str, path: &str) -> Result<String, HttpError> {
    let bytes = hex::decode(value).map_err(|_| {
        HttpError::invalid_field(path, "invalid_hex", "key part must be hexadecimal")
    })?;
    String::from_utf8(bytes).map_err(|_| {
        HttpError::invalid_field(
            path,
            "invalid_namespace",
            "key namespace must be hexadecimal UTF-8",
        )
    })
}
