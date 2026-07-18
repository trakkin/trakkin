use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};

use crate::{
    Application,
    error::Error,
    http::{
        dto::providers::{ConfigurationFieldResponse, ProviderResponse},
        error::ErrorResponse,
    },
};

pub(super) fn router() -> Router<Arc<Application>> {
    Router::new()
        .route("/api/v1/providers", get(list_providers))
        .route("/api/v1/providers/{id}/settings", get(describe_provider))
}

#[utoipa::path(
    get, path = "/api/v1/providers",
    tag = "providers",
    summary = "List installed providers",
    responses(
        (status = 200, description = "Installed providers.", body = Vec<ProviderResponse>)
    )
)]
pub(in crate::http) async fn list_providers(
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

#[utoipa::path(
    get, path = "/api/v1/providers/{id}/settings",
    tag = "providers",
    summary = "Describe the settings a provider needs",
    params(("id" = String, Path, description = "ID of the provider.")),
    responses(
        (status = 200, description = "Settings of a new connection.", body = Vec<ConfigurationFieldResponse>),
        (status = 404, description = "The provider is not installed.", body = ErrorResponse),
        (status = 502, description = "The provider or its service is unavailable.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn describe_provider(
    State(application): State<Arc<Application>>,
    Path(id): Path<String>,
) -> Result<Json<Vec<ConfigurationFieldResponse>>, Error> {
    let fields = application.connections.describe(&id).await?;
    Ok(Json(fields.into_iter().map(Into::into).collect()))
}
