pub(super) mod connections;
pub(super) mod mappings;
pub(super) mod providers;
pub(super) mod sources;
pub(super) mod sync;

use std::sync::Arc;

use axum::{Router, routing::get};

use crate::{Application, http::openapi::get_openapi};

pub(super) fn router() -> Router<Arc<Application>> {
    Router::new()
        .route("/health", get(async || "ok"))
        .route("/api/v1/openapi.json", get(get_openapi))
        .merge(connections::router())
        .merge(mappings::router())
        .merge(providers::router())
        .merge(sources::router())
        .merge(sync::router())
}
