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

use crate::{
    Application,
    error::Error,
    sync::{self, Change, Plan, Route, Run, Write},
};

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
struct PlanResponse {
    changes: Vec<ChangeResponse>,
    unmatched: Vec<ItemResponse>,
}

#[derive(Serialize)]
struct ChangeResponse {
    item: ItemResponse,
    destination: ItemResponse,
}

#[derive(Serialize)]
struct RunResponse {
    writes: Vec<WriteResponse>,
    unmatched: Vec<ItemResponse>,
}

#[derive(Serialize)]
struct WriteResponse {
    #[serde(flatten)]
    change: ChangeResponse,
    error: Option<ErrorResponse>,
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

impl From<Plan> for PlanResponse {
    fn from(plan: Plan) -> Self {
        Self {
            changes: plan.changes.into_iter().map(Into::into).collect(),
            unmatched: plan.unmatched.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Change> for ChangeResponse {
    fn from(change: Change) -> Self {
        Self {
            item: change.item.into(),
            destination: change.destination.into(),
        }
    }
}

impl From<Run> for RunResponse {
    fn from(run: Run) -> Self {
        Self {
            writes: run.writes.into_iter().map(Into::into).collect(),
            unmatched: run.unmatched.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Write> for WriteResponse {
    fn from(write: Write) -> Self {
        Self {
            change: write.change.into(),
            error: write.error.as_ref().map(Into::into),
        }
    }
}

impl From<&Error> for ErrorResponse {
    fn from(error: &Error) -> Self {
        Self {
            code: error.code(),
            message: error.to_string(),
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::ConnectionNotFound(_) => StatusCode::NOT_FOUND,
            Self::Provider(status) if status.code() == Code::NotFound => StatusCode::NOT_FOUND,
            Self::Mappings(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::ProviderStart(_) | Self::Provider(_) => StatusCode::BAD_GATEWAY,
        };
        (status, Json(ErrorResponse::from(&self))).into_response()
    }
}

pub fn router(application: Arc<Application>) -> Router {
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
        .route("/api/v1/sync/preview", routing::post(preview_sync))
        .route("/api/v1/sync/runs", routing::post(run_sync))
        .with_state(application)
}

async fn list_connections(
    State(application): State<Arc<Application>>,
) -> Json<Vec<ConnectionResponse>> {
    let connections = application
        .connections
        .iter()
        .map(|(id, connection)| ConnectionResponse {
            id: id.clone(),
            name: connection.name().to_owned(),
        });
    Json(connections.collect())
}

async fn list_sources(
    State(application): State<Arc<Application>>,
    Path(id): Path<String>,
) -> Result<Json<Vec<SourceResponse>>, Error> {
    let sources = application.connections.get(&id)?.sources().await?;
    Ok(Json(
        sources.into_iter().map(SourceResponse::from).collect(),
    ))
}

async fn list_items(
    State(application): State<Arc<Application>>,
    Path((id, source)): Path<(String, String)>,
) -> Result<Json<Vec<ItemResponse>>, Error> {
    let items = application.connections.get(&id)?.items(source).await?;
    Ok(Json(items.into_iter().map(ItemResponse::from).collect()))
}

async fn preview_sync(
    State(application): State<Arc<Application>>,
    Json(route): Json<Route>,
) -> Result<Json<PlanResponse>, Error> {
    Ok(Json(sync::preview(&application, route).await?.into()))
}

async fn run_sync(
    State(application): State<Arc<Application>>,
    Json(route): Json<Route>,
) -> Result<Json<RunResponse>, Error> {
    Ok(Json(sync::run(&application, route).await?.into()))
}
