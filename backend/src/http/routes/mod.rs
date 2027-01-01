pub(super) mod activity;
mod audit;
pub(super) mod auth;
pub(super) mod callbacks;
pub(super) mod catalog;
pub(super) mod connections;
pub(super) mod images;
pub(super) mod instance;
pub(super) mod logs;
pub(super) mod mappings;
pub(super) mod notifications;
pub(super) mod operations;
pub(super) mod providers;
pub(super) mod setup;
pub(super) mod sync;
pub(super) mod users;

use axum::{Router, extract::DefaultBodyLimit, middleware, routing::get};

use crate::http::{
    auth::{Access, authorize},
    state::HttpState,
};

pub(super) fn router(state: HttpState) -> Router<HttpState> {
    let protect = |access, routes: Router<HttpState>| {
        routes.route_layer(middleware::from_fn_with_state(
            (state.application.auth.clone(), access),
            authorize,
        ))
    };
    let personal = Router::new()
        .merge(activity::router())
        .merge(callbacks::administration())
        .merge(connections::router())
        .merge(images::router())
        .merge(mappings::router())
        .merge(notifications::router())
        .merge(operations::router())
        .merge(providers::router())
        .merge(catalog::router())
        .merge(sync::router());
    let audit = |resource| audit::Audit::new(&state, resource);
    let administration = Router::new()
        .merge(mappings::administration(&audit("Mappings")))
        .merge(providers::administration(&audit("Providers")))
        .merge(audit("Configuration").failures(instance::router()))
        .merge(logs::router());
    let sign_in = auth::router().merge(setup::router());
    let accounts = Router::new()
        .route("/api/v1/auth/session", get(auth::get_session))
        .merge(protect(Access::SignIn, sign_in))
        .merge(protect(
            Access::Accounts,
            audit("Users").failures(users::router()),
        ))
        .layer(DefaultBodyLimit::max(8192));

    Router::new()
        .merge(accounts)
        .merge(protect(Access::Personal, personal))
        .merge(protect(Access::Administration, administration))
        .route(
            "/api/v1/openapi.json",
            get(crate::http::openapi::get_openapi),
        )
        .route_layer(middleware::from_fn_with_state(
            state,
            super::router::check_origin,
        ))
        .merge(callbacks::router())
}

fn next_cursor<T, C>(rows: &mut Vec<T>, limit: u32, cursor: impl FnOnce(&T) -> C) -> Option<C> {
    if rows.len() <= limit as usize {
        return None;
    }
    rows.truncate(limit as usize);
    rows.last().map(cursor)
}
