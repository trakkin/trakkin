use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, patch, post},
};
use uuid::Uuid;

use crate::{
    Application,
    error::Error,
    http::dto::{
        catalog::SourceResponse,
        connections::{
            ConnectionConfigurationResponse, ConnectionResponse, CreateConnectionRequest,
            ReconfigureConnectionRequest, RenameConnectionRequest,
        },
    },
};

pub(super) fn router() -> Router<Arc<Application>> {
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

async fn list_connections(
    State(application): State<Arc<Application>>,
) -> Result<Json<Vec<ConnectionResponse>>, Error> {
    let connections = application.connections.list().await?;
    Ok(Json(connections.into_iter().map(Into::into).collect()))
}

async fn create_connection(
    State(application): State<Arc<Application>>,
    Json(request): Json<CreateConnectionRequest>,
) -> Result<(StatusCode, Json<ConnectionResponse>), Error> {
    let connection = application.connections.create(request.into()).await?;
    Ok((StatusCode::CREATED, Json(connection.into())))
}

async fn rename_connection(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
    Json(request): Json<RenameConnectionRequest>,
) -> Result<Json<ConnectionResponse>, Error> {
    let connection = application
        .connections
        .rename(id, &request.display_name)
        .await?;
    Ok(Json(connection.into()))
}

async fn get_configuration(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<ConnectionConfigurationResponse>, Error> {
    let configuration = application.connections.configuration(id).await?;
    Ok(Json(configuration.into()))
}

async fn reconfigure_connection(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
    Json(request): Json<ReconfigureConnectionRequest>,
) -> Result<StatusCode, Error> {
    application
        .connections
        .reconfigure(id, request.settings)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_connection(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Error> {
    application.connections.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list_sources(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<SourceResponse>>, Error> {
    let sources = application.connections.sources(id).await?;
    Ok(Json(sources.into_iter().map(Into::into).collect()))
}

async fn discover_sources(
    State(application): State<Arc<Application>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<SourceResponse>>, Error> {
    let sources = application.connections.discover(id).await?;
    Ok(Json(sources.into_iter().map(Into::into).collect()))
}
