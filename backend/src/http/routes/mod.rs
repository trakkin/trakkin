mod connections;
mod providers;
mod sources;
mod sync;

use std::sync::Arc;

use axum::{Router, routing::get};

use crate::Application;

pub(super) fn router() -> Router<Arc<Application>> {
    Router::new()
        .route("/health", get(async || "ok"))
        .merge(connections::router())
        .merge(providers::router())
        .merge(sources::router())
        .merge(sync::router())
}
