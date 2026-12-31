use axum::{
    Extension, Json, Router,
    extract::{
        Path, State,
        rejection::{JsonRejection, PathRejection},
    },
    http::StatusCode,
    routing::{get, patch, post, put},
};
use serde::Deserialize;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::{
    adapters::contract::{AdapterSecret, AdapterSecretPatch, AdapterSetting},
    http::{
        dto::connections::{
            AdapterSettingRequest, AuthenticationStepResponse, ConnectionChecks,
            ConnectionDeletionImpactResponse, ConnectionDirectoryResponse,
            ConnectionInspectionResponse, ConnectionResponse, ConnectionSourceResponse,
            ContinueAuthenticationRequest, CreateConnectionRequest, DeleteConnectionRequest,
            ReconfigureConnectionRequest, RenameConnectionRequest, SelectConnectionSourcesRequest,
            StartAuthenticationRequest,
        },
        error::{ErrorResponse, HttpError},
        state::HttpState,
    },
    models::auth::User,
    services::connections::{
        BeginConnectionDeletion, CancelConnectionAuthentication, ChangeConnectionChecks,
        ContinueConnectionAuthentication, CreateConnection, InspectConnection,
        ReconfigureConnection, RenameConnection, SourceSelection, StartConnectionAuthentication,
    },
    storage::discovery::ConnectionDiscovery,
};

const AUTHENTICATION_LIFETIME_MINUTES: i64 = 10;

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ConnectionPath {
    #[doc = "Connection ID in your workspace."]
    connection_id: Uuid,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct DiscoveryPath {
    #[doc = "Connection that owns the discovery job."]
    connection_id: Uuid,
    #[doc = "ID returned when discovery started."]
    discovery_id: Uuid,
}

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ConnectionAuthenticationPath {
    #[doc = "Connection used to start sign-in."]
    connection_id: Uuid,
    #[doc = "ID of the sign-in attempt, not the provider account ID."]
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
            patch(rename_connection),
        )
        .route(
            "/api/v1/connections/{connection_id}/checks",
            put(change_connection_checks),
        )
        .route(
            "/api/v1/connections/{connection_id}/configuration",
            put(reconfigure_connection),
        )
        .route(
            "/api/v1/connections/{connection_id}/sources",
            get(list_connection_sources).put(select_connection_sources),
        )
        .route(
            "/api/v1/connections/{connection_id}/deletion-impact",
            get(get_connection_deletion_impact),
        )
        .route(
            "/api/v1/connections/{connection_id}/deletion",
            post(delete_connection),
        )
        .route(
            "/api/v1/connections/{connection_id}/inspection",
            get(inspect_connection),
        )
        .route(
            "/api/v1/connections/{connection_id}/authentications",
            post(start_authentication),
        )
        .route(
            "/api/v1/connections/{connection_id}/authentications/{authentication_id}/continuation",
            post(continue_authentication),
        )
        .route(
            "/api/v1/connections/{connection_id}/authentications/{authentication_id}/cancellation",
            post(cancel_authentication),
        )
        .route(
            "/api/v1/connections/{connection_id}/discovery",
            post(start_source_discovery).get(get_source_discovery),
        )
        .route(
            "/api/v1/connections/{connection_id}/discovery/{discovery_id}/cancellation",
            post(cancel_source_discovery),
        )
}

#[utoipa::path(
    get, path = "/api/v1/connections",
    tag = "connections",
    summary = "List connections and their libraries",
    description = "Reads the last discovery results. To check for new libraries, start source discovery \
        on the connection.",
    responses(
        (
            status = 200,
            description = "Connections in your workspace, including their known sources.",
            body = [ConnectionDirectoryResponse]
        ),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ErrorResponse)
    )
)]
pub(super) async fn list_connections(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
) -> Result<Json<Vec<ConnectionDirectoryResponse>>, HttpError> {
    let directory = state.application.connections.directory(user.id).await?;
    Ok(Json(
        directory
            .into_iter()
            .map(|entry| ConnectionDirectoryResponse::from_entry(entry, state.public_url()))
            .collect::<Result<_, crate::error::ApplicationError>>()?,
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
        (status = 201, description = "The saved connection.", body = ConnectionResponse),
        (status = 400, description = "The connection settings or credentials are invalid.", body = ErrorResponse),
        (status = 404, description = "The provider is not installed.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ErrorResponse)
    )
)]
pub(super) async fn create_connection(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    payload: Result<Json<CreateConnectionRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<ConnectionResponse>), HttpError> {
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    let connection = state
        .application
        .connections
        .create_connection(CreateConnection {
            user_id: user.id,
            connection_id: crate::random_uuid()?,
            provider_id: payload.provider_id,
            display_name: payload.display_name,
            settings: payload
                .settings
                .into_iter()
                .map(|setting| AdapterSetting {
                    key: setting.key,
                    value: setting.value.into(),
                })
                .collect(),
            secrets: payload
                .secrets
                .into_iter()
                .map(|secret| AdapterSecret {
                    key: secret.key,
                    value: secret.value.0,
                })
                .collect(),
            created_at: OffsetDateTime::now_utc(),
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(ConnectionResponse::from_summary(connection)?),
    ))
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
        (status = 200, description = "The renamed connection.", body = ConnectionResponse),
        (status = 400, description = "The display name is invalid.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn rename_connection(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
    payload: Result<Json<RenameConnectionRequest>, JsonRejection>,
) -> Result<Json<ConnectionResponse>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    let connection = state
        .application
        .connections
        .rename_connection(
            user.id,
            RenameConnection {
                connection_id: path.connection_id,
                display_name: payload.display_name,
                renamed_at: OffsetDateTime::now_utc(),
            },
        )
        .await?;
    Ok(Json(ConnectionResponse::from_summary(connection)?))
}

#[utoipa::path(
    put, path = "/api/v1/connections/{connection_id}/checks",
    tag = "connections",
    summary = "Choose when to check for changes",
    description = "Applies to all libraries of the connection. A new library is always scanned once.",
    params(ConnectionPath),
    request_body = ConnectionChecks,
    responses(
        (status = 200, description = "The connection with its new checks.", body = ConnectionResponse),
        (status = 400, description = "The timer is invalid.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn change_connection_checks(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
    payload: Result<Json<ConnectionChecks>, JsonRejection>,
) -> Result<Json<ConnectionResponse>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let Json(checks) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    let connection = state
        .application
        .connections
        .change_checks(
            user.id,
            ChangeConnectionChecks {
                connection_id: path.connection_id,
                checks: checks.into(),
                changed_at: OffsetDateTime::now_utc(),
            },
        )
        .await?;
    Ok(Json(ConnectionResponse::from_summary(connection)?))
}

#[utoipa::path(
    put, path = "/api/v1/connections/{connection_id}/configuration",
    tag = "connections",
    summary = "Replace connection settings",
    description = "Send the complete settings list and only the secrets you want to change. A secret \
        patch with no value removes that secret.",
    params(ConnectionPath),
    request_body = ReconfigureConnectionRequest,
    responses(
        (status = 200, description = "The connection after reconfiguration.", body = ConnectionResponse),
        (status = 400, description = "The settings or secret patches are invalid.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse),
        (status = 409, description = "The connection is busy or unavailable.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ErrorResponse)
    )
)]
pub(super) async fn reconfigure_connection(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
    payload: Result<Json<ReconfigureConnectionRequest>, JsonRejection>,
) -> Result<Json<ConnectionResponse>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    let connection = state
        .application
        .connections
        .reconfigure_connection(
            user.id,
            ReconfigureConnection {
                connection_id: path.connection_id,
                settings: adapter_settings(payload.settings),
                secret_patches: payload
                    .secret_patches
                    .into_iter()
                    .map(|patch| match patch.value {
                        Some(value) => AdapterSecretPatch::Set {
                            key: patch.key,
                            value: value.0,
                        },
                        None => AdapterSecretPatch::Remove { key: patch.key },
                    })
                    .collect(),
                reconfigured_at: OffsetDateTime::now_utc(),
            },
        )
        .await?;
    Ok(Json(ConnectionResponse::from_summary(connection)?))
}

#[utoipa::path(
    get, path = "/api/v1/connections/{connection_id}/sources",
    tag = "connections",
    summary = "List discovered libraries",
    description = "Use the source IDs from this list to select libraries for scanning or \
        synchronization. This request does not run discovery.",
    params(ConnectionPath),
    responses(
        (
            status = 200,
            description = "Known sources and their current selection state.",
            body = [ConnectionSourceResponse]
        ),
        (status = 400, description = "The connection ID is invalid.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn list_connection_sources(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
) -> Result<Json<Vec<ConnectionSourceResponse>>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let sources = state
        .application
        .connections
        .list_connection_sources(user.id, path.connection_id)
        .await?;
    Ok(Json(
        sources
            .into_iter()
            .map(|source| ConnectionSourceResponse::from_summary(source, state.public_url()))
            .collect(),
    ))
}

#[utoipa::path(
    put, path = "/api/v1/connections/{connection_id}/sources",
    tag = "connections",
    summary = "Choose which libraries to include",
    description = "Send the full set of source IDs to keep. If removing a source would interrupt \
        synchronization, review the impact before resubmitting with `confirmSynchronizationImpact` set \
        to `true`.",
    params(ConnectionPath),
    request_body = SelectConnectionSourcesRequest,
    responses(
        (
            status = 200,
            description = "Sources with their updated selection state.",
            body = [ConnectionSourceResponse]
        ),
        (status = 400, description = "The selection contains an invalid source.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse),
        (
            status = 409,
            description = "The selection needs confirmation or the connection is busy.",
            body = ErrorResponse
        )
    )
)]
pub(super) async fn select_connection_sources(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
    payload: Result<Json<SelectConnectionSourcesRequest>, JsonRejection>,
) -> Result<Json<Vec<ConnectionSourceResponse>>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    let sources = state
        .application
        .connections
        .select_connection_sources(
            user.id,
            path.connection_id,
            SourceSelection {
                source_ids: payload.source_ids,
                confirm_synchronization_impact: payload.confirm_synchronization_impact,
                scan: payload.scan,
            },
        )
        .await?;
    Ok(Json(
        sources
            .into_iter()
            .map(|source| ConnectionSourceResponse::from_summary(source, state.public_url()))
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
            body = ConnectionDeletionImpactResponse
        ),
        (status = 400, description = "The connection ID is invalid.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn get_connection_deletion_impact(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
) -> Result<Json<ConnectionDeletionImpactResponse>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let impact = state
        .application
        .connections
        .connection_deletion_impact(user.id, path.connection_id)
        .await?;
    Ok(Json(ConnectionDeletionImpactResponse::from(impact)))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{connection_id}/deletion",
    tag = "connections",
    summary = "Disconnect or forget a connection",
    description = "Set `confirmed` to `true`. Disconnecting drops credentials and pauses affected \
        policies. Set `forget` to `true` to also remove the connection, its libraries and their \
        policies.",
    params(ConnectionPath),
    request_body = DeleteConnectionRequest,
    responses(
        (
            status = 200,
            description = "The impact recorded for the disconnection.",
            body = ConnectionDeletionImpactResponse
        ),
        (status = 400, description = "The request is invalid or lacks confirmation.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse),
        (
            status = 409,
            description = "Work is still in progress or a write has an unresolved outcome.",
            body = ErrorResponse
        ),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ErrorResponse)
    )
)]
pub(super) async fn delete_connection(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
    payload: Result<Json<DeleteConnectionRequest>, JsonRejection>,
) -> Result<Json<ConnectionDeletionImpactResponse>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    if !payload.confirmed {
        return Err(HttpError::invalid_field(
            "confirmed",
            "confirmation_required",
            "connection deletion must be explicitly confirmed",
        ));
    }
    let impact = state
        .application
        .connections
        .delete_connection(
            user.id,
            BeginConnectionDeletion {
                connection_id: path.connection_id,
                forget: payload.forget,
                disabled_at: OffsetDateTime::now_utc(),
            },
        )
        .await?;
    Ok(Json(ConnectionDeletionImpactResponse::from(impact)))
}

#[utoipa::path(
    get, path = "/api/v1/connections/{connection_id}/inspection",
    tag = "connections",
    summary = "Inspect connection settings and sign-in methods",
    description = "Asks the provider which fields it accepts and checks the saved settings. Configured \
        secrets appear by key only.",
    params(ConnectionPath),
    responses(
        (
            status = 200,
            description = "Configuration fields, validation problems and sign-in options.",
            body = ConnectionInspectionResponse
        ),
        (status = 400, description = "The connection ID or saved configuration is invalid.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse),
        (
            status = 409,
            description = "The connection cannot be inspected in its current state.",
            body = ErrorResponse
        ),
        (status = 422, description = "The provider rejected the request.", body = ErrorResponse),
        (status = 429, description = "The provider is limiting requests. Check `retry` before trying again.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ErrorResponse),
        (status = 502, description = "The provider returned an invalid response.", body = ErrorResponse),
        (status = 503, description = "The provider is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn inspect_connection(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
) -> Result<Json<ConnectionInspectionResponse>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let inspection = state
        .application
        .connection_interaction
        .inspect_connection(
            user.id,
            InspectConnection {
                connection_id: path.connection_id,
                process_instance_id: format!("inspection-{}", crate::random_uuid()?),
            },
        )
        .await?;
    Ok(Json(ConnectionInspectionResponse::from_inspection(
        inspection,
    )))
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
        (status = 201, description = "The first step of the sign-in attempt.", body = AuthenticationStepResponse),
        (status = 400, description = "The method or its input is invalid.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse),
        (status = 409, description = "The connection is busy or cannot start a new attempt.", body = ErrorResponse),
        (status = 422, description = "The provider rejected the request.", body = ErrorResponse),
        (status = 429, description = "The provider is limiting requests. Check `retry` before trying again.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ErrorResponse),
        (status = 502, description = "The provider returned an invalid response.", body = ErrorResponse),
        (status = 503, description = "The provider is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn start_authentication(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
    payload: Result<Json<StartAuthenticationRequest>, JsonRejection>,
) -> Result<(StatusCode, Json<AuthenticationStepResponse>), HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    if payload.method.trim().is_empty() {
        return Err(HttpError::invalid_field(
            "method",
            "required",
            "authentication method is required",
        ));
    }
    let now = OffsetDateTime::now_utc();
    let started = state
        .application
        .connection_interaction
        .start_connection_authentication(
            user.id,
            StartConnectionAuthentication {
                authentication_id: crate::random_uuid()?,
                connection_id: path.connection_id,
                process_instance_id: format!("authentication-{}", crate::random_uuid()?),
                method: payload.method,
                values: adapter_settings(payload.values),
                expires_at: now + Duration::minutes(AUTHENTICATION_LIFETIME_MINUTES),
                started_at: now,
            },
        )
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(AuthenticationStepResponse::from_started(started)),
    ))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{connection_id}/authentications/{authentication_id}/continuation",
    tag = "connections",
    summary = "Continue a sign-in attempt",
    description = "Supply the fields requested by the last prompt. If the provider is waiting for \
        approval elsewhere, wait for `retryAfter` and poll with an empty `values` list.",
    params(ConnectionAuthenticationPath),
    request_body = ContinueAuthenticationRequest,
    responses(
        (status = 200, description = "The latest sign-in step.", body = AuthenticationStepResponse),
        (status = 400, description = "The submitted fields are invalid.", body = ErrorResponse),
        (status = 404, description = "The connection or attempt was not found.", body = ErrorResponse),
        (
            status = 409,
            description = "The attempt is no longer active or its provider session is unavailable.",
            body = ErrorResponse
        ),
        (status = 422, description = "The provider rejected the request.", body = ErrorResponse),
        (status = 429, description = "The provider is limiting requests. Check `retry` before trying again.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ErrorResponse),
        (status = 502, description = "The provider returned an invalid response.", body = ErrorResponse),
        (status = 503, description = "The provider is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn continue_authentication(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionAuthenticationPath>, PathRejection>,
    payload: Result<Json<ContinueAuthenticationRequest>, JsonRejection>,
) -> Result<Json<AuthenticationStepResponse>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    let Json(payload) =
        payload.map_err(|_| HttpError::invalid_request("request body is invalid"))?;
    let now = OffsetDateTime::now_utc();
    let step = state
        .application
        .connection_interaction
        .continue_connection_authentication(
            user.id,
            ContinueConnectionAuthentication {
                authentication_id: path.authentication_id,
                connection_id: path.connection_id,
                values: adapter_settings(payload.values),
                expires_at: now + Duration::minutes(AUTHENTICATION_LIFETIME_MINUTES),
                continued_at: now,
            },
        )
        .await?;
    Ok(Json(AuthenticationStepResponse::from_step(
        path.authentication_id,
        step,
    )))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{connection_id}/authentications/{authentication_id}/cancellation",
    tag = "connections",
    summary = "Cancel a sign-in attempt",
    description = "Cancels only the attempt identified in the path. To sign in again, start a new \
        attempt.",
    params(ConnectionAuthenticationPath),
    responses(
        (status = 200, description = "The cancelled sign-in step.", body = AuthenticationStepResponse),
        (status = 400, description = "The connection or sign-in ID is invalid.", body = ErrorResponse),
        (status = 404, description = "The connection or attempt was not found.", body = ErrorResponse),
        (
            status = 409,
            description = "The attempt is no longer active or its provider session is unavailable.",
            body = ErrorResponse
        ),
        (status = 500, description = "Trakkin could not complete the connection request.", body = ErrorResponse)
    )
)]
pub(super) async fn cancel_authentication(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionAuthenticationPath>, PathRejection>,
) -> Result<Json<AuthenticationStepResponse>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    state
        .application
        .connection_interaction
        .cancel_connection_authentication(
            user.id,
            CancelConnectionAuthentication {
                authentication_id: path.authentication_id,
                connection_id: path.connection_id,
                cancelled_at: OffsetDateTime::now_utc(),
            },
        )
        .await?;
    Ok(Json(AuthenticationStepResponse::cancelled(
        path.authentication_id,
    )))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{connection_id}/discovery",
    tag = "connections",
    summary = "Discover libraries on a connection",
    description = "Queues a check for accounts and libraries. If a check is already in progress, \
        Trakkin returns that job instead of starting another.",
    params(ConnectionPath),
    responses(
        (status = 202, description = "The queued or active discovery job.", body = ConnectionDiscovery),
        (status = 400, description = "A path parameter is invalid.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn start_source_discovery(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
) -> Result<(StatusCode, Json<ConnectionDiscovery>), HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    Ok((
        StatusCode::ACCEPTED,
        Json(
            state
                .application
                .discovery
                .enqueue(
                    user.id,
                    path.connection_id,
                    crate::random_uuid()?,
                    crate::runtime::diagnostics::request_id(),
                )
                .await?,
        ),
    ))
}

#[utoipa::path(
    get, path = "/api/v1/connections/{connection_id}/discovery",
    tag = "connections",
    summary = "Check source discovery",
    description = "Poll until `terminal` is true, then fetch the connection's sources to see the \
        results.",
    params(ConnectionPath),
    responses(
        (
            status = 200,
            description = "The latest discovery job, or `null` if none has run.",
            body = Option<ConnectionDiscovery>
        ),
        (status = 400, description = "A path parameter is invalid.", body = ErrorResponse),
        (status = 404, description = "The connection was not found in this workspace.", body = ErrorResponse)
    )
)]
pub(super) async fn get_source_discovery(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<ConnectionPath>, PathRejection>,
) -> Result<Json<Option<ConnectionDiscovery>>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    Ok(Json(
        state
            .application
            .discovery
            .get_for_user(user.id, path.connection_id)
            .await?,
    ))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{connection_id}/discovery/{discovery_id}/cancellation",
    tag = "connections",
    summary = "Request cancellation of source discovery",
    description = "A running job may still be stopping when this request returns. Check `terminal` \
        before starting a replacement.",
    params(DiscoveryPath),
    responses(
        (
            status = 200,
            description = "The discovery job after the cancellation request.",
            body = ConnectionDiscovery
        ),
        (status = 400, description = "A path parameter is invalid.", body = ErrorResponse),
        (status = 404, description = "The connection or discovery job was not found.", body = ErrorResponse)
    )
)]
pub(super) async fn cancel_source_discovery(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    path: Result<Path<DiscoveryPath>, PathRejection>,
) -> Result<Json<ConnectionDiscovery>, HttpError> {
    let Path(path) = path.map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
    Ok(Json(
        state
            .application
            .discovery
            .cancel(user.id, path.connection_id, path.discovery_id)
            .await?,
    ))
}

fn adapter_settings(settings: Vec<AdapterSettingRequest>) -> Vec<AdapterSetting> {
    settings
        .into_iter()
        .map(|setting| AdapterSetting {
            key: setting.key,
            value: setting.value.into(),
        })
        .collect()
}
