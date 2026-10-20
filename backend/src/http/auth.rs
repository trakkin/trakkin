use std::sync::Arc;

use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use uuid::Uuid;

use super::error::HttpError;
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::User,
    services::auth::{AuthService, SESSION_SECONDS},
};

pub(super) const SESSION_COOKIE: &str = "trakkin_session";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    SignIn,
    SignedIn,
}

pub(super) async fn authorize(
    State((auth, access)): State<(Arc<AuthService>, Access)>,
    request: Request,
    next: Next,
) -> Result<Response, HttpError> {
    let shared = auth.disabled().await?;
    if shared && access == Access::SignIn {
        return Err(HttpError(ApplicationError::new(
            ApplicationErrorCode::AccessDenied,
            "Authentication is disabled on this instance",
        )));
    }
    if access == Access::SignIn {
        return Ok(next.run(request).await);
    }
    let user = if shared {
        User::shared()
    } else {
        auth.session_user(session_token(request.headers()))
            .await?
            .ok_or_else(sign_in_required)?
    };
    if let Some(expected) = request.headers().get("x-trakkin-user")
        && expected.as_bytes() != user.id.to_string().as_bytes()
    {
        return Err(sign_in_required());
    }
    Ok(next.run(request).await)
}

fn sign_in_required() -> HttpError {
    HttpError(ApplicationError::new(
        ApplicationErrorCode::SignInRequired,
        "Sign in to continue",
    ))
}

pub(super) fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| {
            (key == SESSION_COOKIE
                && value.len() == 64
                && value.bytes().all(|b| b.is_ascii_hexdigit()))
            .then_some(value)
        })
}

fn session_cookie(auth: &AuthService, token: &str, seconds: i64) -> HeaderValue {
    let path = match auth.public_url.prefix() {
        "" => "/",
        prefix => prefix,
    };
    let secure = if auth.public_url.secure_cookies() {
        "; Secure"
    } else {
        ""
    };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={token}; Path={path}; HttpOnly; SameSite=Lax; Max-Age={seconds}{secure}"
    ))
    .expect("hexadecimal cookie value")
}

pub(super) async fn issue(
    auth: &AuthService,
    headers: &HeaderMap,
    user: Uuid,
) -> Result<HeaderValue, HttpError> {
    let token = auth.start_session(session_token(headers), user).await?;
    Ok(session_cookie(auth, &token, SESSION_SECONDS))
}

pub(super) fn session_response(cookie: HeaderValue) -> Response {
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

pub(super) fn clear_session(auth: &AuthService) -> Response {
    session_response(session_cookie(auth, "", 0))
}
