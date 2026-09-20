use std::sync::Arc;

use axum::{
    Router,
    extract::Request,
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::Response,
};

use crate::{
    Application,
    http::{error::HttpError, routes, state},
};

pub fn router(application: Arc<Application>) -> Router {
    let http_state = state::HttpState { application };
    let public_url = http_state.public_url();
    let app = routes::router().fallback(async || (StatusCode::NOT_FOUND, HttpError::not_found()));
    public_url
        .mount(app)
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

async fn no_store(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response
        .headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    response
}
