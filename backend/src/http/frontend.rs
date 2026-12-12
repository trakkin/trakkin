use axum::{
    Router,
    extract::Request,
    http::{Method, StatusCode},
    response::IntoResponse,
};
#[cfg(feature = "bundled")]
use rust_embed::Embed;
#[cfg(feature = "bundled")]
use trakkin_web::Frontend;
use trakkin_web::PublicUrl;

use crate::http::{error::HttpError, state::HttpState};

#[cfg(feature = "bundled")]
#[derive(Embed)]
#[folder = "../frontend/"]
#[include = "build/**"]
struct Assets;

pub(super) fn mount(router: Router<HttpState>, _public_url: &PublicUrl) -> Router<HttpState> {
    #[cfg(feature = "bundled")]
    let frontend = Frontend::new(_public_url, |name| Assets::get(&format!("build/{name}")));

    router.fallback(async move |request: Request| {
        let path = request.uri().path();
        if path == "/api" || path.starts_with("/api/") {
            return (StatusCode::NOT_FOUND, HttpError::not_found()).into_response();
        }
        if !matches!(*request.method(), Method::GET | Method::HEAD) {
            return StatusCode::METHOD_NOT_ALLOWED.into_response();
        }
        #[cfg(feature = "bundled")]
        if let Some(frontend) = &frontend
            && let Some(name) = asset_name(path)
        {
            return frontend.serve(name, request.method(), request.headers());
        }
        StatusCode::NOT_FOUND.into_response()
    })
}

#[cfg(feature = "bundled")]
fn asset_name(path: &str) -> Option<&str> {
    let name = path.strip_prefix('/')?;
    let segment = name.split('/').next()?;
    if matches!(segment, "callbacks" | "livez" | "readyz") {
        return None;
    }
    if segment != "_app" && !name.rsplit('/').next()?.contains('.') {
        Some("index.html")
    } else {
        Some(name)
    }
}
