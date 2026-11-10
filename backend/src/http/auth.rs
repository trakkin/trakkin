use std::sync::Arc;

use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{dto::auth::LoginRedirect, error::HttpError};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::User,
    services::auth::{AuthService, Authorization, FLOW_SECONDS, SessionSource},
};

pub(super) const SESSION_COOKIE: &str = "trakkin_session";
const COOKIE_LIMIT: i64 = 400 * 86400;
const FLOW_COOKIE: &str = "trakkin_oidc";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Access {
    SignIn,
    Personal,
    Administration,
    Accounts,
}

fn forbidden(message: &str) -> HttpError {
    HttpError(ApplicationError::new(
        ApplicationErrorCode::AccessDenied,
        message,
    ))
}

pub(super) async fn authorize(
    State((auth, access)): State<(Arc<AuthService>, Access)>,
    mut request: Request,
    next: Next,
) -> Result<Response, HttpError> {
    let shared = auth.disabled().await?;
    if shared && matches!(access, Access::SignIn | Access::Accounts) {
        return Err(forbidden("Authentication is disabled on this instance"));
    }
    if access == Access::SignIn {
        return Ok(next.run(request).await);
    }
    let mut renewal = None;
    let user = if shared {
        User::shared()
    } else {
        let token = session_token(request.headers()).ok_or_else(sign_in_required)?;
        let active = !request.headers().contains_key("x-trakkin-background");
        let session = auth
            .authorize(token, active)
            .await?
            .ok_or_else(sign_in_required)?;
        if active
            && session
                .expires_at
                .is_none_or(|end| (end - session.issued_at).whole_seconds() > COOKIE_LIMIT)
        {
            let seconds = session.expires_at.map_or(COOKIE_LIMIT, |end| {
                (end - OffsetDateTime::now_utc())
                    .whole_seconds()
                    .clamp(1, COOKIE_LIMIT)
            });
            renewal = Some(set_cookie(&auth, SESSION_COOKIE, token, seconds));
        }
        session.user
    };
    if let Some(expected) = request.headers().get("x-trakkin-user")
        && expected.as_bytes() != user.id.to_string().as_bytes()
    {
        return Err(sign_in_required());
    }
    if matches!(access, Access::Administration | Access::Accounts) && !user.admin {
        return Err(forbidden("Administrator access is required"));
    }
    request.extensions_mut().insert(user);
    let mut response = next.run(request).await;
    if let Some(cookie) = renewal
        && !response.headers().contains_key(header::SET_COOKIE)
    {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    Ok(response)
}

pub(super) fn sign_in_required() -> HttpError {
    HttpError(ApplicationError::new(
        ApplicationErrorCode::SignInRequired,
        "Sign in to continue",
    ))
}

pub(super) fn session_token(headers: &HeaderMap) -> Option<&str> {
    cookie(headers, SESSION_COOKIE)
}

pub(super) fn flow_token(headers: &HeaderMap) -> Option<&str> {
    cookie(headers, FLOW_COOKIE)
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| {
            (key == name && value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
                .then_some(value)
        })
}

fn set_cookie(auth: &AuthService, name: &str, token: &str, seconds: i64) -> HeaderValue {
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
        "{name}={token}; Path={path}; HttpOnly; SameSite=Lax; Max-Age={seconds}{secure}"
    ))
    .expect("hexadecimal cookie value")
}

pub(super) fn flow_cookie(auth: &AuthService, binding: &str) -> HeaderValue {
    let seconds = if binding.is_empty() { 0 } else { FLOW_SECONDS };
    set_cookie(auth, FLOW_COOKIE, binding, i64::from(seconds))
}

pub(super) fn oidc_response(auth: &AuthService, authorization: Authorization) -> Response {
    (
        [(
            header::SET_COOKIE,
            flow_cookie(auth, &authorization.binding),
        )],
        axum::Json(LoginRedirect {
            url: authorization.url,
        }),
    )
        .into_response()
}

pub(super) fn origin(headers: &HeaderMap) -> Option<&str> {
    headers.get(header::ORIGIN)?.to_str().ok()
}

pub(super) async fn issue(
    auth: &AuthService,
    headers: &HeaderMap,
    user: Uuid,
    source: SessionSource,
) -> Result<HeaderValue, HttpError> {
    let (token, lifetime) = auth
        .start_session(session_token(headers), user, source)
        .await?;
    Ok(set_cookie(
        auth,
        SESSION_COOKIE,
        &token,
        lifetime.unwrap_or(COOKIE_LIMIT).min(COOKIE_LIMIT),
    ))
}

pub(super) fn session_response(cookie: HeaderValue) -> Response {
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

pub(super) fn clear_session(auth: &AuthService) -> Response {
    session_response(set_cookie(auth, SESSION_COOKIE, "", 0))
}
