use axum::{Json, Router, extract::State, routing::get};

use crate::http::{
    dto::providers::{ConfigurationFieldResponse, ProviderResponse},
    error::{ApiPath, ErrorResponse, HttpError},
    state::HttpState,
};

pub(super) fn router() -> Router<HttpState> {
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
pub(super) async fn list_providers(
    State(state): State<HttpState>,
) -> Result<Json<Vec<ProviderResponse>>, HttpError> {
    let providers = state.application.connections.providers()?;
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
        (status = 503, description = "The provider or its service is unavailable.", body = ErrorResponse)
    )
)]
pub(super) async fn describe_provider(
    State(state): State<HttpState>,
    ApiPath(id): ApiPath<String>,
) -> Result<Json<Vec<ConfigurationFieldResponse>>, HttpError> {
    let fields = state.application.connections.describe(&id).await?;
    Ok(Json(fields.into_iter().map(Into::into).collect()))
}
