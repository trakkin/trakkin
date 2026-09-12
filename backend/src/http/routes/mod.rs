pub(super) mod connections;
pub(super) mod mappings;
pub(super) mod providers;
pub(super) mod sources;
pub(super) mod sync;

use axum::{Router, routing::get};

use crate::http::state::HttpState;

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .merge(connections::router())
        .merge(mappings::router())
        .merge(providers::router())
        .merge(sources::router())
        .merge(sync::router())
        .route(
            "/api/v1/openapi.json",
            get(crate::http::openapi::get_openapi),
        )
}
