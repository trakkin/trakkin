use axum::{
    Json, Router,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::any,
};
use serde::Serialize;
use utoipa::ToSchema;

/// A failed request. Use `code` to decide how to handle it and `message` to explain it to the user.
#[derive(Clone, Debug, Serialize, ToSchema, thiserror::Error)]
#[serde(rename_all = "camelCase")]
#[error("{message}")]
pub struct Problem {
    #[serde(skip)]
    status: StatusCode,
    #[schema(value_type = String)]
    code: &'static str,
    message: String,
    /// Empty for errors that affect the whole request.
    field_problems: Vec<FieldProblem>,
}

/// A validation problem with one input.
#[derive(Clone, Debug, Serialize, ToSchema)]
pub struct FieldProblem {
    pub path: String,
    pub code: String,
    pub message: String,
}

impl Problem {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            field_problems: Vec::new(),
        }
    }

    pub fn with_fields(mut self, fields: Vec<FieldProblem>) -> Self {
        self.field_problems = fields;
        self
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn into_message(self) -> String {
        self.message
    }

    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", message)
    }

    pub fn sign_in_required(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "sign_in_required", message)
    }

    pub fn access_denied(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "access_denied", message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", message)
    }

    pub fn rate_limited(message: impl Into<String>) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", message)
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", message)
    }

    pub fn method_not_allowed() -> Self {
        Self::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "method_not_allowed",
            "This path doesn't support this method.",
        )
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(&self)).into_response();
        response.extensions_mut().insert(self);
        response
    }
}

// Even without a bundled frontend, unknown API paths must return a JSON error.
pub fn api_fallback<S: Clone + Send + Sync + 'static>(router: Router<S>) -> Router<S> {
    let missing = any(async || Problem::not_found("This API path doesn't exist."));
    router
        .route("/api", missing.clone())
        .route("/api/", missing.clone())
        .route("/api/{*path}", missing)
        .method_not_allowed_fallback(async || Problem::method_not_allowed())
}
