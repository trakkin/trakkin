use axum::{
    Extension, Json, Router,
    body::to_bytes,
    extract::{Request, State},
    http::{StatusCode, header},
    routing::{get, post},
};
use serde::Serialize;
use trakkin_provider_sdk::library::MAX_CALLBACK_BODY_BYTES;
use trakkin_web::ApiPath;
use uuid::Uuid;

use crate::{
    adapters::provider::library::Callback,
    error::ApplicationError,
    http::{
        error::{HttpError, ProviderProblem},
        state::HttpState,
    },
    models::auth::User,
};

static CALLBACKS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);

#[derive(Serialize, utoipa::ToSchema)]
#[schema(description = "The private webhook address for a connection.")]
pub(super) struct CallbackEndpoint {
    /// This path includes the deployment prefix. Do not include it in public logs.
    path: String,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new().route("/callbacks/v1/{key}", post(callback))
}

pub(super) fn administration() -> Router<HttpState> {
    Router::new().route(
        "/api/v1/connections/{connection_id}/callback-endpoint",
        get(get_callback_endpoint),
    )
}

#[utoipa::path(
    get, path = "/api/v1/connections/{connection_id}/callback-endpoint",
    tag = "connections",
    summary = "Get the callback path for a connection",
    description = "Resolve the returned path against the public origin of this Trakkin instance when \
        configuring a provider webhook. Treat the URL as a secret.",
    params(
        ("connection_id" = Uuid, Path, description = "Connection ID in your workspace.")
    ),
    responses(
        (status = 200, description = "A relative path for incoming provider callbacks.", body = CallbackEndpoint),
        (status = 400, description = "The connection is unavailable.", body = ProviderProblem)
    )
)]
pub(super) async fn get_callback_endpoint(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(id): ApiPath<Uuid>,
) -> Result<Json<CallbackEndpoint>, HttpError> {
    let key = state
        .application
        .catalog
        .store
        .callback_key(user.id, id)
        .await
        .map_err(ApplicationError::from)?
        .ok_or_else(|| HttpError::invalid_request("The connection is unavailable"))?;
    Ok(Json(CallbackEndpoint {
        path: format!("{}/callbacks/v1/{key}", state.public_url().prefix()),
    }))
}

async fn callback(
    State(state): State<HttpState>,
    ApiPath(key): ApiPath<Uuid>,
    request: Request,
) -> Result<StatusCode, HttpError> {
    let Ok(_permit) = CALLBACKS.try_acquire() else {
        return Ok(StatusCode::TOO_MANY_REQUESTS);
    };
    let Some(media_type) = request
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|header| header.as_bytes().to_vec())
    else {
        return Ok(StatusCode::BAD_REQUEST);
    };
    let Ok(body) = to_bytes(request.into_body(), MAX_CALLBACK_BODY_BYTES).await else {
        return Ok(StatusCode::PAYLOAD_TOO_LARGE);
    };
    let status = state
        .application
        .catalog
        .callback(
            key,
            Callback {
                media_type,
                body: body.to_vec(),
            },
        )
        .await?;
    Ok(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY))
}
