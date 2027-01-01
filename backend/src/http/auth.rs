use std::{sync::Arc, time::Duration};

use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use time::OffsetDateTime;
use trakkin_web::{MAX_COOKIE_LIFETIME, clear_cookie, set_cookie, token_cookie};
use uuid::Uuid;

use super::{dto::auth::SignInRedirect, error::HttpError};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::User,
    services::auth::{AuthService, Authorization, FLOW_SECONDS, SessionSource},
};

pub(super) const SESSION_COOKIE: &str = "trakkin_session";
const MAX_COOKIE_SECONDS: i64 = MAX_COOKIE_LIFETIME.as_secs() as i64;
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
        return Err(forbidden("Authentication is disabled on this instance."));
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
                .is_none_or(|end| (end - session.issued_at).whole_seconds() > MAX_COOKIE_SECONDS)
        {
            let seconds = session.expires_at.map_or(MAX_COOKIE_SECONDS, |end| {
                (end - OffsetDateTime::now_utc())
                    .whole_seconds()
                    .clamp(1, MAX_COOKIE_SECONDS)
            });
            renewal = Some(set_cookie(
                &auth.public_url,
                SESSION_COOKIE,
                token,
                Duration::from_secs(seconds as u64),
            ));
        }
        session.user
    };
    if let Some(expected) = request.headers().get("x-trakkin-user")
        && expected.as_bytes() != user.id.to_string().as_bytes()
    {
        return Err(sign_in_required());
    }
    if matches!(access, Access::Administration | Access::Accounts) && !user.admin {
        return Err(forbidden("Administrator access is required."));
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
        "Sign in to continue.",
    ))
}

pub(super) fn session_token(headers: &HeaderMap) -> Option<&str> {
    token_cookie(headers, SESSION_COOKIE)
}

pub(super) fn flow_token(headers: &HeaderMap) -> Option<&str> {
    token_cookie(headers, FLOW_COOKIE)
}

pub(super) fn flow_cookie(auth: &AuthService, binding: &str) -> HeaderValue {
    if binding.is_empty() {
        clear_cookie(&auth.public_url, FLOW_COOKIE)
    } else {
        set_cookie(
            &auth.public_url,
            FLOW_COOKIE,
            binding,
            Duration::from_secs(FLOW_SECONDS as u64),
        )
    }
}

pub(super) fn oidc_response(auth: &AuthService, authorization: Authorization) -> Response {
    (
        [(
            header::SET_COOKIE,
            flow_cookie(auth, &authorization.binding),
        )],
        axum::Json(SignInRedirect {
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
        &auth.public_url,
        SESSION_COOKIE,
        &token,
        Duration::from_secs(lifetime.unwrap_or(MAX_COOKIE_SECONDS) as u64),
    ))
}

pub(super) fn session_response(cookie: HeaderValue) -> Response {
    (StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response()
}

pub(super) fn clear_session(auth: &AuthService) -> Response {
    session_response(clear_cookie(&auth.public_url, SESSION_COOKIE))
}
