mod dto;
mod error;
mod openapi;
mod routes;

use std::sync::Arc;

use axum::Router;

use crate::Application;

pub use openapi::openapi;

pub fn router(application: Arc<Application>) -> Router {
    routes::router().with_state(application)
}
