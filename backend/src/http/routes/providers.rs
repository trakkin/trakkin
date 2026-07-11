use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};

use crate::{
    Application,
    error::Error,
    http::dto::providers::{ConfigurationFieldResponse, ProviderResponse},
};

pub(super) fn router() -> Router<Arc<Application>> {
    Router::new()
        .route("/api/v1/providers", get(list_providers))
        .route("/api/v1/providers/{id}/settings", get(describe_provider))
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
