use axum::{
    Extension, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, patch, post, put},
};
use serde::Deserialize;
use time::{Duration, OffsetDateTime};
use trakkin_provider_sdk::control;
use trakkin_web::{ApiPath, JsonBody};
use uuid::Uuid;

use crate::{
    http::{
        dto::connections::{
            AuthenticationStep, ConfigurationValue, Connection, ConnectionDirectoryEntry,
            ConnectionInspection, ConnectionLibrary, ContinueAuthenticationRequest,
            CreateConnectionRequest, DeleteConnectionRequest, RenameConnectionRequest,
            SelectConnectionLibrariesRequest, StartAuthenticationRequest,
            UpdateConnectionConfigurationRequest,
        },
        error::{HttpError, ProviderProblem},
        state::HttpState,
    },
    models::auth::User,
    models::connections::{
        ConnectionChecks, ConnectionDeletionImpact, ConnectionDiscovery, ContinueAuthentication,
        CreateConnection, LibrarySelection, ReconfigureConnection, StartAuthentication,
    },
};

const AUTHENTICATION_LIFETIME_MINUTES: i64 = 10;

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ConnectionPath {
    /// Connection ID in your workspace.
    connection_id: Uuid,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct DiscoveryPath {
    /// Connection that owns the discovery job.
    connection_id: Uuid,
    /// ID returned when discovery started.
    discovery_id: Uuid,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ConnectionAuthenticationPath {
    /// Connection used to start sign-in.
    connection_id: Uuid,
    /// ID of the sign-in attempt, not the provider account ID.
    authentication_id: Uuid,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/connections",
            get(list_connections).post(create_connection),
        )
        .route(
            "/api/v1/connections/{connection_id}",
            patch(rename_connection).delete(delete_connection),
        )
        .route(
            "/api/v1/connections/{connection_id}/checks",
            put(update_connection_checks),
        )
        .route(
            "/api/v1/connections/{connection_id}/configuration",
            put(update_connection_configuration),
        )
        .route(
            "/api/v1/connections/{connection_id}/libraries",
            get(list_connection_libraries).put(select_connection_libraries),
        )
        .route(
            "/api/v1/connections/{connection_id}/deletion-impact",
            get(get_connection_deletion_impact),
        )
        .route(
            "/api/v1/connections/{connection_id}/inspect",
            get(inspect_connection),
        )
        .route(
            "/api/v1/connections/{connection_id}/authentications",
            post(start_authentication),
        )
        .route(
            "/api/v1/connections/{connection_id}/authentications/{authentication_id}/continue",
            post(continue_authentication),
        )
        .route(
            "/api/v1/connections/{connection_id}/authentications/{authentication_id}/cancel",
            post(cancel_authentication),
        )
        .route(
            "/api/v1/connections/{connection_id}/discoveries",
            post(start_discovery),
        )
        .route(
            "/api/v1/connections/{connection_id}/discoveries/latest",
            get(get_latest_discovery),
        )
        .route(
            "/api/v1/connections/{connection_id}/discoveries/{discovery_id}/cancel",
            post(cancel_discovery),
        )
}

#[utoipa::path(
    get, path = "/api/v1/connections",
    tag = "connections",
    summary = "List connections and their libraries",
    description = "Reads the last discovery results. To check for new libraries, start library discovery \
        on the connection.",
    responses(
        (
            status = 200,
            description = "Connections in your workspace, including their known libraries.",
            body = [ConnectionDirectoryEntry]
        ),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ProviderProblem)
    )
)]
pub(super) async fn list_connections(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
) -> Result<Json<Vec<ConnectionDirectoryEntry>>, HttpError> {
    let directory = state.application.connections.directory(user.id).await?;
    Ok(Json(
        directory
            .into_iter()
            .map(|entry| ConnectionDirectoryEntry::new(entry, state.public_url()))
            .collect(),
    ))
}

#[utoipa::path(
    post, path = "/api/v1/connections",
    tag = "connections",
    summary = "Create a connection",
    description = "Use the ID of an installed provider. Creating the connection stores its \
        configuration. To find out how to sign in, inspect the new connection.",
    request_body = CreateConnectionRequest,
    responses(
        (status = 201, description = "The saved connection.", body = Connection),
        (status = 400, description = "The connection settings or credentials are invalid.", body = ProviderProblem),
        (status = 404, description = "The provider is not installed.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ProviderProblem)
    )
)]
pub(super) async fn create_connection(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    JsonBody(payload): JsonBody<CreateConnectionRequest>,
) -> Result<(StatusCode, Json<Connection>), HttpError> {
    let connection = state
        .application
        .connections
        .create(CreateConnection {
            user_id: user.id,
            connection_id: crate::random_uuid()?,
            provider_id: payload.provider_id,
            display_name: payload.display_name,
            settings: payload
                .settings
                .into_iter()
                .map(|setting| control::ConfigurationValue {
                    key: setting.key,
                    value: setting.value.into(),
                })
                .collect(),
            secrets: payload
                .secrets
                .into_iter()
                .map(|secret| control::SecretValue {
                    key: secret.key,
                    value: secret.value.0,
                })
                .collect(),
        })
        .await?;
    Ok((StatusCode::CREATED, Json(Connection::from(connection))))
}

#[utoipa::path(
    patch, path = "/api/v1/connections/{connection_id}",
    tag = "connections",
    summary = "Rename a connection",
    description = "Changes the display name in Trakkin. The provider account and its libraries keep \
        their names.",
    params(ConnectionPath),
    request_body = RenameConnectionRequest,
    responses(
        (status = 200, description = "The renamed connection.", body = Connection),
        (status = 400, description = "The display name is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn rename_connection(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
    JsonBody(payload): JsonBody<RenameConnectionRequest>,
) -> Result<Json<Connection>, HttpError> {
    let connection = state
        .application
        .connections
        .rename(user.id, path.connection_id, &payload.display_name)
        .await?;
    Ok(Json(Connection::from(connection)))
}

#[utoipa::path(
    put, path = "/api/v1/connections/{connection_id}/checks",
    tag = "connections",
    summary = "Choose when to check for changes",
    description = "Applies to all libraries of the connection. A new library is always scanned once.",
    params(ConnectionPath),
    request_body = ConnectionChecks,
    responses(
        (status = 200, description = "The connection with its new checks.", body = Connection),
        (status = 400, description = "The timer is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn update_connection_checks(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
    JsonBody(checks): JsonBody<ConnectionChecks>,
) -> Result<Json<Connection>, HttpError> {
    let connection = state
        .application
        .connections
        .update_checks(user.id, path.connection_id, checks)
        .await?;
    Ok(Json(Connection::from(connection)))
}

#[utoipa::path(
    put, path = "/api/v1/connections/{connection_id}/configuration",
    tag = "connections",
    summary = "Replace connection settings",
    description = "Send the complete settings list and only the secrets you want to change. A secret \
        patch with no value removes that secret.",
    params(ConnectionPath),
    request_body = UpdateConnectionConfigurationRequest,
    responses(
        (status = 200, description = "The connection after reconfiguration.", body = Connection),
        (status = 400, description = "The settings or secret patches are invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem),
        (status = 409, description = "The connection is busy or unavailable.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ProviderProblem)
    )
)]
pub(super) async fn update_connection_configuration(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
    JsonBody(payload): JsonBody<UpdateConnectionConfigurationRequest>,
) -> Result<Json<Connection>, HttpError> {
    let connection = state
        .application
        .connections
        .reconfigure(
            user.id,
            ReconfigureConnection {
                connection_id: path.connection_id,
                settings: configuration_values(payload.settings),
                secret_patches: payload
                    .secret_patches
                    .into_iter()
                    .map(|patch| match patch.value {
                        Some(value) => control::SecretPatch::Set {
                            key: patch.key,
                            value: value.0,
                        },
                        None => control::SecretPatch::Remove { key: patch.key },
                    })
                    .collect(),
            },
        )
        .await?;
    Ok(Json(Connection::from(connection)))
}

#[utoipa::path(
    get, path = "/api/v1/connections/{connection_id}/libraries",
    tag = "connections",
    summary = "List discovered libraries",
    description = "Use the library IDs from this list to select libraries for scanning or \
        synchronization. This request does not run discovery.",
    params(ConnectionPath),
    responses(
        (
            status = 200,
            description = "Known libraries and their current selection state.",
            body = [ConnectionLibrary]
        ),
        (status = 400, description = "The connection ID is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn list_connection_libraries(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
) -> Result<Json<Vec<ConnectionLibrary>>, HttpError> {
    let libraries = state
        .application
        .connections
        .libraries(user.id, path.connection_id)
        .await?;
    Ok(Json(
        libraries
            .into_iter()
            .map(|library| ConnectionLibrary::new(library, state.public_url()))
            .collect(),
    ))
}

#[utoipa::path(
    put, path = "/api/v1/connections/{connection_id}/libraries",
    tag = "connections",
    summary = "Choose which libraries to include",
    description = "Send the full set of library IDs to keep. If removing a library would interrupt \
        synchronization, review the impact before resubmitting with `confirmSynchronizationImpact` set \
        to `true`.",
    params(ConnectionPath),
    request_body = SelectConnectionLibrariesRequest,
    responses(
        (
            status = 200,
            description = "Libraries with their updated selection state.",
            body = [ConnectionLibrary]
        ),
        (status = 400, description = "The selection contains an invalid library.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem),
        (
            status = 409,
            description = "The selection needs confirmation or the connection is busy.",
            body = ProviderProblem
        )
    )
)]
pub(super) async fn select_connection_libraries(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
    JsonBody(payload): JsonBody<SelectConnectionLibrariesRequest>,
) -> Result<Json<Vec<ConnectionLibrary>>, HttpError> {
    let libraries = state
        .application
        .connections
        .select_libraries(
            user.id,
            path.connection_id,
            LibrarySelection {
                library_ids: payload.library_ids,
                confirm_sync_impact: payload.confirm_synchronization_impact,
                scan: payload.scan,
            },
        )
        .await?;
    Ok(Json(
        libraries
            .into_iter()
            .map(|library| ConnectionLibrary::new(library, state.public_url()))
            .collect(),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/connections/{connection_id}/deletion-impact",
    tag = "connections",
    summary = "Check what disconnecting will affect",
    description = "Counts the libraries and outstanding work tied to the connection without changing \
        it.",
    params(ConnectionPath),
    responses(
        (
            status = 200,
            description = "A snapshot of the connection's dependencies.",
            body = ConnectionDeletionImpact
        ),
        (status = 400, description = "The connection ID is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn get_connection_deletion_impact(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
) -> Result<Json<ConnectionDeletionImpact>, HttpError> {
    let impact = state
        .application
        .connections
        .deletion_impact(user.id, path.connection_id)
        .await?;
    Ok(Json(impact))
}

#[utoipa::path(
    delete, path = "/api/v1/connections/{connection_id}",
    tag = "connections",
    summary = "Disconnect or forget a connection",
    description = "Disconnecting drops credentials and pauses affected \
        policies. Set `forget` to `true` to also remove the connection, its libraries and their \
        policies.",
    params(ConnectionPath),
    request_body = DeleteConnectionRequest,
    responses(
        (
            status = 200,
            description = "The impact recorded for the disconnection.",
            body = ConnectionDeletionImpact
        ),
        (status = 400, description = "The request is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem),
        (
            status = 409,
            description = "Work is still in progress or a write has an unresolved outcome.",
            body = ProviderProblem
        ),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ProviderProblem)
    )
)]
pub(super) async fn delete_connection(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
    JsonBody(payload): JsonBody<DeleteConnectionRequest>,
) -> Result<Json<ConnectionDeletionImpact>, HttpError> {
    let impact = state
        .application
        .connections
        .delete(user.id, path.connection_id, payload.forget)
        .await?;
    Ok(Json(impact))
}

#[utoipa::path(
    get, path = "/api/v1/connections/{connection_id}/inspect",
    tag = "connections",
    summary = "Inspect connection settings and sign-in methods",
    description = "Asks the provider which fields it accepts and checks the saved settings. Configured \
        secrets appear by key only.",
    params(ConnectionPath),
    responses(
        (
            status = 200,
            description = "Configuration fields, validation problems and sign-in options.",
            body = ConnectionInspection
        ),
        (status = 400, description = "The connection ID or saved configuration is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem),
        (
            status = 409,
            description = "The connection cannot be inspected in its current state.",
            body = ProviderProblem
        ),
        (status = 422, description = "The provider rejected the request.", body = ProviderProblem),
        (status = 429, description = "The provider is limiting requests. Check `retry` before trying again.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ProviderProblem),
        (status = 502, description = "The provider returned an invalid response.", body = ProviderProblem),
        (status = 503, description = "The provider is unavailable.", body = ProviderProblem)
    )
)]
pub(super) async fn inspect_connection(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
) -> Result<Json<ConnectionInspection>, HttpError> {
    let inspection = state
        .application
        .connection_interaction
        .inspect(
            user.id,
            path.connection_id,
            format!("inspection-{}", crate::random_uuid()?),
        )
        .await?;
    Ok(Json(ConnectionInspection::from_inspection(inspection)))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{connection_id}/authentications",
    tag = "connections",
    summary = "Start signing in to a provider",
    description = "Choose a method from the connection inspection. If sign-in does not finish \
        immediately, keep the returned ID. Continue within 10 minutes to keep the attempt active.",
    params(ConnectionPath),
    request_body = StartAuthenticationRequest,
    responses(
        (status = 201, description = "The first step of the sign-in attempt.", body = AuthenticationStep),
        (status = 400, description = "The method or its input is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem),
        (status = 409, description = "The connection is busy or cannot start a new attempt.", body = ProviderProblem),
        (status = 422, description = "The provider rejected the request.", body = ProviderProblem),
        (status = 429, description = "The provider is limiting requests. Check `retry` before trying again.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ProviderProblem),
        (status = 502, description = "The provider returned an invalid response.", body = ProviderProblem),
        (status = 503, description = "The provider is unavailable.", body = ProviderProblem)
    )
)]
pub(super) async fn start_authentication(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
    JsonBody(payload): JsonBody<StartAuthenticationRequest>,
) -> Result<(StatusCode, Json<AuthenticationStep>), HttpError> {
    if payload.method.trim().is_empty() {
        return Err(HttpError::invalid_field(
            "method",
            "required",
            "authentication method is required",
        ));
    }
    let now = OffsetDateTime::now_utc();
    let authentication_id = crate::random_uuid()?;
    let started = state
        .application
        .connection_interaction
        .start_authentication(
            user.id,
            StartAuthentication {
                authentication_id,
                connection_id: path.connection_id,
                process_instance_id: format!("authentication-{}", crate::random_uuid()?),
                method: payload.method,
                values: configuration_values(payload.values),
                expires_at: now + Duration::minutes(AUTHENTICATION_LIFETIME_MINUTES),
            },
        )
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(AuthenticationStep::from_step(authentication_id, started)),
    ))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{connection_id}/authentications/{authentication_id}/continue",
    tag = "connections",
    summary = "Continue a sign-in attempt",
    description = "Supply the fields requested by the last prompt. If the provider is waiting for \
        approval elsewhere, wait for `retryAfter` and poll with an empty `values` list.",
    params(ConnectionAuthenticationPath),
    request_body = ContinueAuthenticationRequest,
    responses(
        (status = 200, description = "The latest sign-in step.", body = AuthenticationStep),
        (status = 400, description = "The submitted fields are invalid.", body = ProviderProblem),
        (status = 404, description = "The connection or attempt was not found.", body = ProviderProblem),
        (
            status = 409,
            description = "The attempt is no longer active or its provider session is unavailable.",
            body = ProviderProblem
        ),
        (status = 422, description = "The provider rejected the request.", body = ProviderProblem),
        (status = 429, description = "The provider is limiting requests. Check `retry` before trying again.", body = ProviderProblem),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ProviderProblem),
        (status = 502, description = "The provider returned an invalid response.", body = ProviderProblem),
        (status = 503, description = "The provider is unavailable.", body = ProviderProblem)
    )
)]
pub(super) async fn continue_authentication(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionAuthenticationPath>,
    JsonBody(payload): JsonBody<ContinueAuthenticationRequest>,
) -> Result<Json<AuthenticationStep>, HttpError> {
    let now = OffsetDateTime::now_utc();
    let step = state
        .application
        .connection_interaction
        .continue_authentication(
            user.id,
            ContinueAuthentication {
                authentication_id: path.authentication_id,
                connection_id: path.connection_id,
                values: configuration_values(payload.values),
                expires_at: now + Duration::minutes(AUTHENTICATION_LIFETIME_MINUTES),
            },
        )
        .await?;
    Ok(Json(AuthenticationStep::from_step(
        path.authentication_id,
        step,
    )))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{connection_id}/authentications/{authentication_id}/cancel",
    tag = "connections",
    summary = "Cancel a sign-in attempt",
    description = "Cancels only the attempt identified in the path. To sign in again, start a new \
        attempt.",
    params(ConnectionAuthenticationPath),
    responses(
        (status = 200, description = "The cancelled sign-in step.", body = AuthenticationStep),
        (status = 400, description = "The connection or sign-in ID is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection or attempt was not found.", body = ProviderProblem),
        (
            status = 409,
            description = "The attempt is no longer active or its provider session is unavailable.",
            body = ProviderProblem
        ),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ProviderProblem)
    )
)]
pub(super) async fn cancel_authentication(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionAuthenticationPath>,
) -> Result<Json<AuthenticationStep>, HttpError> {
    state
        .application
        .connection_interaction
        .cancel_authentication(user.id, path.connection_id, path.authentication_id)
        .await?;
    Ok(Json(AuthenticationStep::cancelled(path.authentication_id)))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{connection_id}/discoveries",
    tag = "connections",
    summary = "Discover libraries on a connection",
    description = "Queues a check for accounts and libraries. If a check is already in progress, \
        Trakkin returns that job instead of starting another.",
    params(ConnectionPath),
    responses(
        (status = 202, description = "The queued or active discovery job.", body = ConnectionDiscovery),
        (status = 400, description = "A path parameter is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn start_discovery(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
) -> Result<(StatusCode, Json<ConnectionDiscovery>), HttpError> {
    Ok((
        StatusCode::ACCEPTED,
        Json(
            state
                .application
                .discovery
                .queue(
                    user.id,
                    path.connection_id,
                    crate::runtime::diagnostics::request_id(),
                )
                .await?,
        ),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/connections/{connection_id}/discoveries/latest",
    tag = "connections",
    summary = "Check library discovery",
    description = "Poll until `terminal` is true, then fetch the connection's libraries to see the \
        results.",
    params(ConnectionPath),
    responses(
        (
            status = 200,
            description = "The latest discovery job, or `null` if none has run.",
            body = Option<ConnectionDiscovery>
        ),
        (status = 400, description = "A path parameter is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found in this workspace.", body = ProviderProblem)
    )
)]
pub(super) async fn get_latest_discovery(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ConnectionPath>,
) -> Result<Json<Option<ConnectionDiscovery>>, HttpError> {
    Ok(Json(
        state
            .application
            .discovery
            .latest_for_user(user.id, path.connection_id)
            .await?,
    ))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{connection_id}/discoveries/{discovery_id}/cancel",
    tag = "connections",
    summary = "Request cancellation of library discovery",
    description = "A running job may still be stopping when this request returns. Check `terminal` \
        before starting a replacement.",
    params(DiscoveryPath),
    responses(
        (
            status = 200,
            description = "The discovery job after the cancellation request.",
            body = ConnectionDiscovery
        ),
        (status = 400, description = "A path parameter is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection or discovery job was not found.", body = ProviderProblem)
    )
)]
pub(super) async fn cancel_discovery(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<DiscoveryPath>,
) -> Result<Json<ConnectionDiscovery>, HttpError> {
    Ok(Json(
        state
            .application
            .discovery
            .cancel(user.id, path.connection_id, path.discovery_id)
            .await?,
    ))
}

fn configuration_values(settings: Vec<ConfigurationValue>) -> Vec<control::ConfigurationValue> {
    settings
        .into_iter()
        .map(|setting| control::ConfigurationValue {
            key: setting.key,
            value: setting.value.into(),
        })
        .collect()
}
