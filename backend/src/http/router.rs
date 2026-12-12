use std::{path::PathBuf, sync::Arc};

use axum::{
    Router,
    extract::{Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::Response,
};

use crate::{
    Application,
    error::{ApplicationError, ApplicationErrorCode},
    http::{error::HttpError, frontend, routes, state},
};

pub fn router(application: Arc<Application>, data_directory: PathBuf) -> Router {
    let http_state = state::state(application, data_directory);
    let public_url = http_state.public_url();
    let app = frontend::mount(routes::router(http_state.clone()), public_url);
    public_url
        .mount(app)
        .merge(routes::operations::health())
        .method_not_allowed_fallback(async || {
            (
                StatusCode::METHOD_NOT_ALLOWED,
                HttpError::method_not_allowed(),
            )
        })
        .layer(middleware::from_fn(no_store))
        .layer(super::diagnostics::layer())
        .layer(middleware::from_fn(super::diagnostics::correlate))
        .with_state(http_state)
}

pub(super) async fn check_origin(
    State(state): State<state::HttpState>,
    request: Request,
    next: Next,
) -> Result<Response, HttpError> {
    if matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return Ok(next.run(request).await);
    }

    let public_url = state.public_url();
    let cross_site = request
        .headers()
        .get("sec-fetch-site")
        .is_some_and(|value| value == "cross-site");
    let mut origins = request.headers().get_all(header::ORIGIN).iter();
    let invalid_origin = origins.next().is_some_and(|header| {
        origins.next().is_some()
            || !header
                .to_str()
                .is_ok_and(|value| match public_url.origin() {
                    Some(expected) => value == expected,
                    None => same_authority(&request, value),
                })
    });
    if cross_site || invalid_origin {
        let message = match public_url.base() {
            Some(url) => format!("Open Trakkin at {url} and try again."),
            None => "Open Trakkin directly and try again.".to_owned(),
        };
        return Err(HttpError(ApplicationError::new(
            ApplicationErrorCode::InvalidOrigin,
            message,
        )));
    }
    Ok(next.run(request).await)
}

fn same_authority(request: &Request, origin: &str) -> bool {
    use axum::http::uri::Authority;

    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    let default_port = match scheme {
        "http" => 80,
        "https" => 443,
        _ => return false,
    };
    if authority.contains(['@', '/', '?', '#', '\\']) {
        return false;
    }
    let Ok(origin) = authority.parse::<Authority>() else {
        return false;
    };
    let target = request.uri().authority().cloned().or_else(|| {
        request
            .headers()
            .get(header::HOST)?
            .to_str()
            .ok()?
            .parse()
            .ok()
    });
    let port = |authority: &Authority| {
        if authority.as_str() == authority.host() {
            Some(default_port)
        } else {
            authority.port_u16()
        }
    };
    target.is_some_and(|target| {
        !target.as_str().contains('@')
            && origin.host().eq_ignore_ascii_case(target.host())
            && port(&origin).is_some_and(|origin_port| Some(origin_port) == port(&target))
    })
}

async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;

    #[test]
    fn origin_must_be_a_bare_authority_on_the_request_host_and_port() {
        let request = Request::builder()
            .header(header::HOST, "TRAKKIN.example:443")
            .body(Body::empty())
            .unwrap();
        assert!(same_authority(&request, "https://trakkin.example"));
        for origin in [
            "https://other.example",
            "http://trakkin.example",
            "https://trakkin.example:65536",
            "https://trakkin.example/path",
            "https://user@trakkin.example",
            "null",
        ] {
            assert!(!same_authority(&request, origin), "{origin}");
        }
        let request = Request::builder()
            .header(header::HOST, "localhost:5173")
            .body(Body::empty())
            .unwrap();
        assert!(same_authority(&request, "http://localhost:5173"));
        assert!(!same_authority(&request, "http://127.0.0.1:5173"));
        assert!(!same_authority(&request, "http://localhost:8725"));
        let request = Request::builder()
            .uri("http://[::1]:8725/api/v1/mappings")
            .body(Body::empty())
            .unwrap();
        assert!(same_authority(&request, "http://[::1]:8725"));
    }
}
