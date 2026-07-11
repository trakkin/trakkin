use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get},
};
use uuid::Uuid;

use crate::{
    Application,
    error::Error,
    http::dto::{
        connections::{ConnectionResponse, CreateConnectionRequest, SourceResponse},
        sync::ItemResponse,
    },
};

pub(super) fn router() -> Router<Arc<Application>> {
    Router::new()
        .route(
            "/api/v1/connections",
            get(list_connections).post(create_connection),
        )
        .route("/api/v1/connections/{id}", delete(delete_connection))
        .route("/api/v1/connections/{id}/sources", get(list_sources))
        .route(
            "/api/v1/connections/{id}/sources/{source}/items",
            get(list_items),
        )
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

async fn list_items(
    State(application): State<Arc<Application>>,
    Path((id, source)): Path<(Uuid, String)>,
) -> Result<Json<Vec<ItemResponse>>, Error> {
    let items = application.connections.items(id, source).await?;
    Ok(Json(items.into_iter().map(Into::into).collect()))
}
