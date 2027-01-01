use axum::Router;
#[cfg(feature = "bundled")]
use axum::{extract::Request, routing::get};
#[cfg(feature = "bundled")]
use rust_embed::Embed;
#[cfg(feature = "bundled")]
use trakkin_web::Frontend;
use trakkin_web::PublicUrl;

use crate::http::state::HttpState;

#[cfg(feature = "bundled")]
#[derive(Embed)]
#[folder = "../frontend/"]
#[include = "build/**"]
struct Assets;

pub(super) fn mount(router: Router<HttpState>, _public_url: &PublicUrl) -> Router<HttpState> {
    #[cfg(feature = "bundled")]
    if let Some(frontend) = Frontend::new(_public_url, &["callbacks"], |name| {
        Assets::get(&format!("build/{name}"))
    }) {
        return router.fallback(get(async move |request: Request| {
            frontend.serve(request.uri().path(), request.method(), request.headers())
        }));
    }
    router
}
