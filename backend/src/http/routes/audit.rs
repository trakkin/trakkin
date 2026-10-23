use std::sync::Arc;

use axum::{
    Extension, Router,
    extract::{RawPathParams, Request, State},
    http::Method,
    middleware::{self, Next},
    response::Response,
    routing::MethodRouter,
};

use crate::{Application, http::state::HttpState, models::auth::User, storage::audit::Event};

#[derive(Clone)]
pub(super) struct Audit {
    application: Arc<Application>,
    resource: &'static str,
    action: Option<&'static str>,
}

impl Audit {
    pub(super) fn new(state: &HttpState, resource: &'static str) -> Self {
        Self {
            application: state.application.clone(),
            resource,
            action: None,
        }
    }

    pub(super) fn track(
        &self,
        action: &'static str,
        method: MethodRouter<HttpState>,
    ) -> MethodRouter<HttpState> {
        method.route_layer(middleware::from_fn_with_state(
            Self {
                action: Some(action),
                ..self.clone()
            },
            record,
        ))
    }

    pub(super) fn failures(self, router: Router<HttpState>) -> Router<HttpState> {
        router.route_layer(middleware::from_fn_with_state(self, record))
    }
}

async fn record(
    State(audit): State<Audit>,
    Extension(user): Extension<User>,
    params: RawPathParams,
    request: Request,
    next: Next,
) -> Response {
    if matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return next.run(request).await;
    }
    let target = params.iter().next().map(|(_, id)| id);
    let response = next.run(request).await;
    let status = response.status();
    if audit.action.is_some() || !status.is_success() {
        let event = Event {
            actor: &user.name,
            resource: audit.resource,
            action: audit.action.unwrap_or("Change rejected"),
            target,
            status: status.as_u16(),
        };
        if let Err(error) = audit.application.instance.record(event).await {
            tracing::error!(%error, "Administrative action could not be recorded");
        }
    }
    response
}
