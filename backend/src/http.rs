use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing,
};
use serde::Serialize;
use trakkin_provider_sdk::{Code, Item, Source};

use crate::{connections::Connections, error::Error};

#[derive(Serialize)]
struct ConnectionResponse {
    id: String,
    name: String,
}

#[derive(Serialize)]
struct SourceResponse {
    key: String,
    name: String,
}

#[derive(Serialize)]
struct ItemResponse {
    key: String,
    title: String,
    references: Vec<String>,
    completed: bool,
}

#[derive(Serialize)]
struct ErrorResponse {
    code: &'static str,
    message: String,
}

impl From<Source> for SourceResponse {
    fn from(source: Source) -> Self {
        Self {
            key: source.key,
            name: source.name,
        }
    }
}

impl From<Item> for ItemResponse {
    fn from(item: Item) -> Self {
        Self {
            key: item.key,
            title: item.title,
            references: item.references,
            completed: item.completed,
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::ConnectionNotFound(_) => StatusCode::NOT_FOUND,
            Self::Provider(status) if status.code() == Code::NotFound => StatusCode::NOT_FOUND,
            Self::ProviderStart(_) | Self::Provider(_) => StatusCode::BAD_GATEWAY,
        };
        let body = ErrorResponse {
            code: self.code(),
            message: self.to_string(),
        };
        (status, Json(body)).into_response()
    }
}

pub fn router(connections: Arc<Connections>) -> Router {
    Router::new()
        .route("/health", routing::get(async || "ok"))
        .route("/api/v1/connections", routing::get(list_connections))
        .route(
            "/api/v1/connections/{id}/sources",
            routing::get(list_sources),
        )
        .route(
            "/api/v1/connections/{id}/sources/{source}/items",
            routing::get(list_items),
        )
        .with_state(connections)
}

async fn list_connections(
    State(connections): State<Arc<Connections>>,
) -> Json<Vec<ConnectionResponse>> {
    let connections = connections
        .iter()
        .map(|(id, connection)| ConnectionResponse {
            id: id.clone(),
            name: connection.name().to_owned(),
        });
    Json(connections.collect())
}

async fn list_sources(
    State(connections): State<Arc<Connections>>,
    Path(id): Path<String>,
) -> Result<Json<Vec<SourceResponse>>, Error> {
    let sources = connections.get(&id)?.sources().await?;
    Ok(Json(
        sources.into_iter().map(SourceResponse::from).collect(),
    ))
}

async fn list_items(
    State(connections): State<Arc<Connections>>,
    Path((id, source)): Path<(String, String)>,
) -> Result<Json<Vec<ItemResponse>>, Error> {
    let items = connections.get(&id)?.items(source).await?;
    Ok(Json(items.into_iter().map(ItemResponse::from).collect()))
}
