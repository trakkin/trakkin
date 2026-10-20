use axum::{Json, Router, extract::State, http::HeaderMap, response::Response, routing::post};

use crate::http::{
    auth::{clear_session, issue, session_response, session_token},
    dto::auth::{Credentials, Session},
    error::{ErrorResponse, HttpError, JsonBody},
    state::HttpState,
};

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/logout", post(logout))
}

#[utoipa::path(
    get, path = "/api/v1/auth/session",
    operation_id = "get_session",
    tag = "authentication",
    summary = "Check the current session",
    description = "Returns a null user when sign-in is required. With authentication disabled, \
        no cookie is needed.",
    responses(
        (status = 200, description = "The current account and setup state.", body = Session)
    )
)]
pub(super) async fn session(
    State(state): State<HttpState>,
    headers: HeaderMap,
) -> Result<Json<Session>, HttpError> {
    Ok(Json(
        state
            .application
            .auth
            .session(session_token(&headers))
            .await?
            .into(),
    ))
}

#[utoipa::path(
    post, path = "/api/v1/auth/login",
    tag = "authentication",
    summary = "Sign in with a password",
    description = "Sets an HTTP-only session cookie that lasts a day.",
    request_body = Credentials,
    responses(
        (status = 204, description = "Signed in."),
        (status = 401, description = "Invalid credentials.", body = ErrorResponse),
        (status = 429, description = "Too many sign-in attempts.", body = ErrorResponse)
    )
)]
pub(super) async fn login(
    State(state): State<HttpState>,
    headers: HeaderMap,
    JsonBody(input): JsonBody<Credentials>,
) -> Result<Response, HttpError> {
    let auth = &state.application.auth;
    let id = auth.login(&input.username, input.password).await?;
    Ok(session_response(issue(auth, &headers, id).await?))
}

#[utoipa::path(
    post, path = "/api/v1/auth/logout",
    tag = "authentication",
    summary = "Sign out",
    description = "Revokes the current session and clears its cookie.",
    responses(
        (status = 204, description = "Signed out.")
    )
)]
pub(super) async fn logout(
    State(state): State<HttpState>,
    headers: HeaderMap,
) -> Result<Response, HttpError> {
    let auth = &state.application.auth;
    auth.logout(session_token(&headers)).await?;
    Ok(clear_session(auth))
}
