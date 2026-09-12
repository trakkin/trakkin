use axum::{Json, Router, extract::State, routing::get};

use crate::{
    error::IntoApplicationError,
    http::{
        dto::providers::ProviderResponse,
        error::{ErrorResponse, HttpError},
        state::HttpState,
    },
    models::providers::ProviderLaunchError,
};

pub(super) fn router() -> Router<HttpState> {
    Router::new().route("/api/v1/providers", get(list_providers))
}

#[utoipa::path(
    get, path = "/api/v1/providers",
    tag = "providers",
    summary = "List installed providers",
    description = "Shows the executables in the provider folder.",
    responses(
        (status = 200, description = "Installed providers.", body = [ProviderResponse]),
        (status = 500, description = "The provider folder could not be read.", body = ErrorResponse)
    )
)]
pub(super) async fn list_providers(
    State(state): State<HttpState>,
) -> Result<Json<Vec<ProviderResponse>>, HttpError> {
    Ok(Json(
        state
            .application
            .providers
            .list()
            .map_err(ProviderLaunchError::from)
            .map_err(IntoApplicationError::into_application_error)?
            .into_iter()
            .map(|provider_id| ProviderResponse { provider_id })
            .collect(),
    ))
}
