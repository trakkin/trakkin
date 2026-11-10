use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, HeaderValue, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use serde::Deserialize;

use crate::{
    http::{
        auth::{
            clear_session, flow_cookie, flow_token, issue, oidc_response, session_response,
            session_token,
        },
        dto::auth::{Credentials, LoginRedirect, Session},
        error::{ApiQuery, ErrorResponse, HttpError, JsonBody},
        state::HttpState,
    },
    services::auth::{AuthService, OIDC_CALLBACK, OidcOutcome, SessionSource},
};

#[derive(Deserialize)]
struct Callback {
    state: Option<String>,
    code: Option<String>,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/auth/login", post(login))
        .route("/api/v1/auth/logout", post(logout))
        .route("/api/v1/auth/oidc", post(start_oidc))
        .route(OIDC_CALLBACK, get(callback))
}

#[utoipa::path(
    get, path = "/api/v1/auth/session",
    operation_id = "get_session",
    tag = "authentication",
    summary = "Check the current session",
    description = "Returns a null user when sign-in is required. With authentication disabled, \
        every caller uses the same workspace without a cookie.",
    responses(
        (status = 200, description = "Sign-in options and current account.", body = Session)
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
    description = "Sets an HTTP-only session cookie using the configured session lifetime.",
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
    let (id, source) = auth.login(&input.username, input.password).await?;
    Ok(session_response(issue(auth, &headers, id, source).await?))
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

#[utoipa::path(
    post, path = "/api/v1/auth/oidc",
    tag = "authentication",
    summary = "Start OpenID Connect sign-in",
    description = "Open the URL in the same browser. The provider redirects to the instance base URL plus \
        /api/v1/auth/oidc/callback.",
    responses(
        (status = 200, description = "The authorization URL.", body = LoginRedirect)
    )
)]
pub(super) async fn start_oidc(State(state): State<HttpState>) -> Result<Response, HttpError> {
    let auth = &state.application.auth;
    Ok(oidc_response(auth, auth.start_oidc().await?))
}

async fn callback(
    State(state): State<HttpState>,
    headers: HeaderMap,
    ApiQuery(query): ApiQuery<Callback>,
) -> Response {
    let auth = &state.application.auth;
    let mut response = match finish_oidc(auth, &headers, query).await {
        Some(response) => response,
        None => {
            let admin = auth
                .session_user(session_token(&headers))
                .await
                .is_ok_and(|user| user.is_some_and(|user| user.admin));
            let location = if admin {
                "/admin/configuration?signin=failed"
            } else {
                "/activity?signin=failed"
            };
            Redirect::to(&auth.public_url.path(location)).into_response()
        }
    };
    response
        .headers_mut()
        .append(header::SET_COOKIE, flow_cookie(auth, ""));
    response.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

async fn finish_oidc(auth: &AuthService, headers: &HeaderMap, query: Callback) -> Option<Response> {
    let outcome = auth
        .finish_oidc(
            flow_token(headers)?,
            &query.state?,
            query.code?,
            session_token(headers),
        )
        .await
        .ok()?;
    match outcome {
        OidcOutcome::SignedIn { user, provider } => {
            let cookie = issue(auth, headers, user, SessionSource::Oidc(provider))
                .await
                .ok()?;
            let redirect = Redirect::to(&auth.public_url.path("/"));
            Some(([(header::SET_COOKIE, cookie)], redirect).into_response())
        }
        OidcOutcome::Connected => {
            Some(Redirect::to(&auth.public_url.path("/admin/configuration")).into_response())
        }
    }
}
