use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::post,
};
use trakkin_web::JsonBody;

use crate::{
    http::{
        auth::{issue, oidc_response, origin, session_response},
        dto::auth::{SetupOidcRequest, SetupPasswordRequest, SignInRedirect, VerifySetupRequest},
        error::{HttpError, ProviderProblem},
        state::HttpState,
    },
    services::auth::SessionSource,
};

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/auth/setup/verify", post(verify_setup))
        .route("/api/v1/auth/setup/password", post(setup_password))
        .route("/api/v1/auth/setup/oidc", post(setup_oidc))
        .route(
            "/api/v1/auth/setup/without-authentication",
            post(setup_without_authentication),
        )
}

#[utoipa::path(
    post, path = "/api/v1/auth/setup/verify",
    tag = "authentication",
    summary = "Check the setup code",
    description = "Validates access to the server console without creating an account.",
    request_body = VerifySetupRequest,
    responses(
        (status = 204, description = "Ready for setup."),
        (status = 403, description = "Invalid code or setup already completed.", body = ProviderProblem)
    )
)]
pub(super) async fn verify_setup(
    State(state): State<HttpState>,
    JsonBody(input): JsonBody<VerifySetupRequest>,
) -> Result<StatusCode, HttpError> {
    state.application.auth.verify_setup(&input.code).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    post, path = "/api/v1/auth/setup/password",
    tag = "authentication",
    summary = "Create the first administrator",
    description = "Sets the administrator's username and password and signs them in.",
    request_body = SetupPasswordRequest,
    responses(
        (status = 204, description = "Administrator created and signed in."),
        (status = 400, description = "Invalid credentials or setup already completed.", body = ProviderProblem)
    )
)]
pub(super) async fn setup_password(
    State(state): State<HttpState>,
    headers: HeaderMap,
    JsonBody(input): JsonBody<SetupPasswordRequest>,
) -> Result<Response, HttpError> {
    let auth = &state.application.auth;
    let id = auth
        .setup_password(
            &input.code,
            &input.credentials.username,
            input.credentials.password,
        )
        .await?;
    Ok(session_response(
        issue(auth, &headers, id, SessionSource::Setup).await?,
    ))
}

#[utoipa::path(
    post, path = "/api/v1/auth/setup/oidc",
    tag = "authentication",
    summary = "Set up an administrator with OpenID Connect",
    description = "Only a successful provider callback creates the first account and activates the provider.",
    request_body = SetupOidcRequest,
    responses(
        (status = 200, description = "Open the authorization URL in the same browser.", body = SignInRedirect)
    )
)]
pub(super) async fn setup_oidc(
    State(state): State<HttpState>,
    headers: HeaderMap,
    JsonBody(input): JsonBody<SetupOidcRequest>,
) -> Result<Response, HttpError> {
    let auth = &state.application.auth;
    let authorization = auth
        .setup_oidc(&input.code, origin(&headers), input.client)
        .await?;
    Ok(oidc_response(auth, authorization))
}

#[utoipa::path(
    post, path = "/api/v1/auth/setup/without-authentication",
    tag = "authentication",
    summary = "Finish setup without sign-in",
    description = "Only for trusted networks. Everyone who can reach this instance gains administrator \
        access to the shared workspace. Requires a valid setup code.",
    request_body = VerifySetupRequest,
    responses(
        (status = 204, description = "Authentication disabled."),
        (status = 403, description = "Invalid setup code or sign-in required by the server.", body = ProviderProblem)
    )
)]
pub(super) async fn setup_without_authentication(
    State(state): State<HttpState>,
    JsonBody(input): JsonBody<VerifySetupRequest>,
) -> Result<StatusCode, HttpError> {
    state.application.auth.setup_shared(&input.code).await?;
    Ok(StatusCode::NO_CONTENT)
}
