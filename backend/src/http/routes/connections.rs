use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, patch, post},
};
use uuid::Uuid;

use crate::http::{
    dto::{
        catalog::SourceResponse,
        connections::{
            ConnectionConfigurationResponse, ConnectionResponse, CreateConnectionRequest,
            ReconfigureConnectionRequest, RenameConnectionRequest,
        },
    },
    error::{ApiPath, ErrorResponse, HttpError, JsonBody},
    state::HttpState,
};

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/connections",
            get(list_connections).post(create_connection),
        )
        .route(
            "/api/v1/connections/{id}",
            patch(rename_connection).delete(delete_connection),
        )
        .route(
            "/api/v1/connections/{id}/configuration",
            get(get_configuration).put(reconfigure_connection),
        )
        .route("/api/v1/connections/{id}/sources", get(list_sources))
        .route("/api/v1/connections/{id}/discovery", post(discover_sources))
}

#[utoipa::path(
    get, path = "/api/v1/connections",
    tag = "connections",
    summary = "List connections",
    responses(
        (status = 200, description = "Connections, oldest first.", body = Vec<ConnectionResponse>)
    )
)]
pub(super) async fn list_connections(
    State(state): State<HttpState>,
) -> Result<Json<Vec<ConnectionResponse>>, HttpError> {
    let connections = state.application.connections.list().await?;
    Ok(Json(connections.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    post, path = "/api/v1/connections",
    tag = "connections",
    summary = "Add a connection",
    request_body = CreateConnectionRequest,
    responses(
        (status = 201, description = "The connection opened and was saved.", body = ConnectionResponse),
        (status = 404, description = "The provider is not installed.", body = ErrorResponse),
        (status = 400, description = "The provider rejected a setting.", body = ErrorResponse),
        (status = 503, description = "The provider or its service is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn create_connection(
    State(state): State<HttpState>,
    JsonBody(request): JsonBody<CreateConnectionRequest>,
) -> Result<(StatusCode, Json<ConnectionResponse>), HttpError> {
    let connection = state.application.connections.create(request.into()).await?;
    Ok((StatusCode::CREATED, Json(connection.into())))
}

#[utoipa::path(
    patch, path = "/api/v1/connections/{id}",
    tag = "connections",
    summary = "Rename a connection",
    params(("id" = Uuid, Path, description = "ID of the connection.")),
    request_body = RenameConnectionRequest,
    responses(
        (status = 200, description = "The renamed connection.", body = ConnectionResponse),
        (status = 404, description = "The connection does not exist.", body = ErrorResponse),
        (status = 400, description = "The name is empty.", body = ErrorResponse)
    )
)]
pub(super) async fn rename_connection(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
    JsonBody(request): JsonBody<RenameConnectionRequest>,
) -> Result<Json<ConnectionResponse>, HttpError> {
    let connection = state
        .application
        .connections
        .rename(id, &request.display_name)
        .await?;
    Ok(Json(connection.into()))
}

#[utoipa::path(
    get, path = "/api/v1/connections/{id}/configuration",
    tag = "connections",
    summary = "Read the settings of a connection",
    params(("id" = Uuid, Path, description = "ID of the connection.")),
    responses(
        (status = 200, description = "Fields with their current values. Secrets are left out.", body = ConnectionConfigurationResponse),
        (status = 404, description = "The connection does not exist.", body = ErrorResponse),
        (status = 503, description = "The provider or its service is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn get_configuration(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<ConnectionConfigurationResponse>, HttpError> {
    let configuration = state.application.connections.configuration(id).await?;
    Ok(Json(configuration.into()))
}

#[utoipa::path(
    put, path = "/api/v1/connections/{id}/configuration",
    tag = "connections",
    summary = "Change the settings of a connection",
    params(("id" = Uuid, Path, description = "ID of the connection.")),
    request_body = ReconfigureConnectionRequest,
    responses(
        (status = 204, description = "The connection opened with the new settings."),
        (status = 404, description = "The connection does not exist.", body = ErrorResponse),
        (status = 400, description = "The provider rejected a setting.", body = ErrorResponse),
        (status = 503, description = "The provider or its service is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn reconfigure_connection(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
    JsonBody(request): JsonBody<ReconfigureConnectionRequest>,
) -> Result<StatusCode, HttpError> {
    state
        .application
        .connections
        .reconfigure(id, request.settings)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    delete, path = "/api/v1/connections/{id}",
    tag = "connections",
    summary = "Remove a connection",
    params(("id" = Uuid, Path, description = "ID of the connection.")),
    responses(
        (status = 204, description = "The connection, its settings and its libraries are gone."),
        (status = 404, description = "The connection does not exist.", body = ErrorResponse)
    )
)]
pub(super) async fn delete_connection(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<StatusCode, HttpError> {
    state.application.connections.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    get, path = "/api/v1/connections/{id}/sources",
    tag = "connections",
    summary = "List the libraries of a connection",
    params(("id" = Uuid, Path, description = "ID of the connection.")),
    responses(
        (status = 200, description = "Libraries found the last time the connection opened.", body = Vec<SourceResponse>),
        (status = 404, description = "The connection does not exist.", body = ErrorResponse)
    )
)]
pub(super) async fn list_sources(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<Vec<SourceResponse>>, HttpError> {
    let sources = state.application.connections.sources(id).await?;
    Ok(Json(sources.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    post, path = "/api/v1/connections/{id}/discovery",
    tag = "connections",
    summary = "Look for new libraries",
    params(("id" = Uuid, Path, description = "ID of the connection.")),
    responses(
        (status = 200, description = "Libraries the service offers now.", body = Vec<SourceResponse>),
        (status = 404, description = "The connection does not exist.", body = ErrorResponse),
        (status = 503, description = "The provider or its service is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn discover_sources(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<Vec<SourceResponse>>, HttpError> {
    let sources = state.application.connections.discover(id).await?;
    Ok(Json(sources.into_iter().map(Into::into).collect()))
}
