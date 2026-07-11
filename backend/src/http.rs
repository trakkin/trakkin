use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing,
};
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, serde::rfc3339};
use trakkin_provider_sdk::{Code, ConfigurationField, Item, Source};
use uuid::Uuid;

use crate::{
    Application,
    connections::NewConnection,
    error::Error,
    storage::connections::{ConnectionPersistenceError, ConnectionSummary},
    sync::{self, Change, Plan, Route, Run, Write},
};

#[derive(Serialize)]
struct ProviderResponse {
    id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigurationFieldResponse {
    key: String,
    display_name: String,
    required: bool,
    secret: bool,
    placeholder: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateConnectionRequest {
    provider_id: String,
    display_name: String,
    settings: BTreeMap<String, String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionResponse {
    id: Uuid,
    provider_id: String,
    display_name: String,
    #[serde(with = "rfc3339")]
    created_at: OffsetDateTime,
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

impl From<ConfigurationField> for ConfigurationFieldResponse {
    fn from(field: ConfigurationField) -> Self {
        Self {
            key: field.key,
            display_name: field.display_name,
            required: field.required,
            secret: field.secret,
            placeholder: field.placeholder,
        }
    }
}

impl From<ConnectionSummary> for ConnectionResponse {
    fn from(connection: ConnectionSummary) -> Self {
        Self {
            id: connection.id,
            provider_id: connection.provider_id,
            display_name: connection.display_name,
            created_at: connection.created_at,
        }
    }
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
            message: match error {
                Error::Connection(ConnectionPersistenceError::Database(_)) => {
                    "the database is not available".to_owned()
                }
                error => error.to_string(),
            },
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::ProviderNotFound(_)
            | Self::Connection(ConnectionPersistenceError::ConnectionNotFound) => {
                StatusCode::NOT_FOUND
            }
            Self::Connection(_) => {
                tracing::error!(error = %self, "request failed");
                StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::Provider(status) if status.code() == Code::NotFound => StatusCode::NOT_FOUND,
            Self::InvalidRequest(_) | Self::Mappings(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::ProviderStart(_) | Self::Provider(_) => StatusCode::BAD_GATEWAY,
        };
        (status, Json(ErrorResponse::from(&self))).into_response()
    }
}

pub fn router(application: Arc<Application>) -> Router {
    Router::new()
        .route("/health", routing::get(async || "ok"))
        .route("/api/v1/providers", routing::get(list_providers))
        .route(
            "/api/v1/providers/{id}/settings",
            routing::get(describe_provider),
        )
        .route(
            "/api/v1/connections",
            routing::get(list_connections).post(create_connection),
        )
        .route(
            "/api/v1/connections/{id}",
            routing::delete(delete_connection),
        )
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

async fn list_providers(
    State(application): State<Arc<Application>>,
) -> Result<Json<Vec<ProviderResponse>>, Error> {
    let providers = application.connections.providers()?;
    Ok(Json(
        providers
            .into_iter()
            .map(|id| ProviderResponse { id })
            .collect(),
    ))
}

async fn describe_provider(
    State(application): State<Arc<Application>>,
    Path(id): Path<String>,
) -> Result<Json<Vec<ConfigurationFieldResponse>>, Error> {
    let fields = application.connections.describe(&id).await?;
    Ok(Json(fields.into_iter().map(Into::into).collect()))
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
    let connection = application
        .connections
        .create(NewConnection {
            provider_id: request.provider_id,
            display_name: request.display_name,
            settings: request.settings,
        })
        .await?;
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
