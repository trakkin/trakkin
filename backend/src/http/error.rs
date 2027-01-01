use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use trakkin_web::{FieldProblem, Problem};
use utoipa::ToSchema;

use crate::error::{
    ApplicationError, ApplicationErrorCode, ApplicationFieldProblem, ApplicationRetryAdvice,
};

/// A failed request, including the provider's own error code and retry advice when available.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProviderProblem {
    #[serde(flatten)]
    problem: Problem,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry: Option<RetryAdvice>,
}

/// Check the outcome of a write before resending it.
#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RetryAdvice {
    retryable: bool,
    /// How long to wait before trying again.
    #[serde(skip_serializing_if = "Option::is_none")]
    after_milliseconds: Option<i64>,
}

#[derive(Debug)]
pub struct HttpError(pub ApplicationError);

impl HttpError {
    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self(ApplicationError::invalid(message))
    }

    pub fn invalid_field(
        path: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self(ApplicationError::field(
            ApplicationErrorCode::InvalidField,
            "The request contains invalid fields.",
            path,
            code,
            message,
        ))
    }

    pub fn invalid_provider_data(message: impl Into<String>) -> Self {
        Self(ApplicationError::new(
            ApplicationErrorCode::InvalidProviderData,
            message,
        ))
    }
}

impl From<crate::storage::connections::ConnectionError> for HttpError {
    fn from(error: crate::storage::connections::ConnectionError) -> Self {
        Self(error.into())
    }
}

impl From<getrandom::Error> for HttpError {
    fn from(error: getrandom::Error) -> Self {
        Self(error.into())
    }
}

impl From<ApplicationError> for HttpError {
    fn from(error: ApplicationError) -> Self {
        Self(error)
    }
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        let mut error = self.0;
        let provider_code = error.take_provider_code();
        let retry = error.take_retry().map(RetryAdvice::from);
        let problem = Problem::new(status(error.code), error.code.as_str(), error.message)
            .with_fields(
                error
                    .field_problems
                    .into_iter()
                    .map(FieldProblem::from)
                    .collect(),
            );
        let body = ProviderProblem {
            problem,
            provider_code,
            retry,
        };
        let mut response = (body.problem.status(), Json(&body)).into_response();
        response.extensions_mut().insert(body.problem);
        response
    }
}

impl From<ApplicationRetryAdvice> for RetryAdvice {
    fn from(advice: ApplicationRetryAdvice) -> Self {
        Self {
            retryable: advice.retryable,
            after_milliseconds: advice.after.map(|delay| {
                // Rounding down could send the next request before the provider allows it.
                let fraction = delay.nanoseconds.max(0) as u32;
                delay
                    .seconds
                    .saturating_mul(1_000)
                    .saturating_add(i64::from(fraction.div_ceil(1_000_000)))
            }),
        }
    }
}

impl From<ApplicationFieldProblem> for FieldProblem {
    fn from(problem: ApplicationFieldProblem) -> Self {
        Self {
            path: problem.path,
            code: problem.code,
            message: problem.message,
        }
    }
}

fn status(code: ApplicationErrorCode) -> StatusCode {
    match code {
        ApplicationErrorCode::SignInRequired => StatusCode::UNAUTHORIZED,
        ApplicationErrorCode::AccessDenied | ApplicationErrorCode::InvalidOrigin => {
            StatusCode::FORBIDDEN
        }
        ApplicationErrorCode::SignInRateLimited | ApplicationErrorCode::ProviderRateLimited => {
            StatusCode::TOO_MANY_REQUESTS
        }
        ApplicationErrorCode::InvalidRequest
        | ApplicationErrorCode::InvalidField
        | ApplicationErrorCode::ProviderInvalidInput => StatusCode::BAD_REQUEST,
        ApplicationErrorCode::ActivityNotFound
        | ApplicationErrorCode::AuthenticationNotFound
        | ApplicationErrorCode::CheckpointNotFound
        | ApplicationErrorCode::ConnectionNotFound
        | ApplicationErrorCode::DiscoveryNotFound
        | ApplicationErrorCode::ImageNotFound
        | ApplicationErrorCode::ItemNotFound
        | ApplicationErrorCode::LibraryNotFound
        | ApplicationErrorCode::MappingNotFound
        | ApplicationErrorCode::MappingSourceNotFound
        | ApplicationErrorCode::NotificationNotFound
        | ApplicationErrorCode::PolicyNotFound
        | ApplicationErrorCode::ProviderNotFound
        | ApplicationErrorCode::ProviderSourceNotFound
        | ApplicationErrorCode::RunNotFound
        | ApplicationErrorCode::UserNotFound => StatusCode::NOT_FOUND,
        ApplicationErrorCode::ConnectionBusy
        | ApplicationErrorCode::ConnectionUnavailable
        | ApplicationErrorCode::LibrarySelectionConfirmationRequired
        | ApplicationErrorCode::AuthenticationNotActive
        | ApplicationErrorCode::AuthenticationSessionUnavailable
        | ApplicationErrorCode::ImageChanged
        | ApplicationErrorCode::ProviderAlreadyInstalled
        | ApplicationErrorCode::ProviderConflict
        | ApplicationErrorCode::MappingsChanged
        | ApplicationErrorCode::SyncChanged => StatusCode::CONFLICT,
        ApplicationErrorCode::ProviderAuthenticationFailed
        | ApplicationErrorCode::ProviderAuthorizationFailed
        | ApplicationErrorCode::ProviderUnsupported => StatusCode::UNPROCESSABLE_ENTITY,
        ApplicationErrorCode::ProviderUnavailable => StatusCode::SERVICE_UNAVAILABLE,
        ApplicationErrorCode::InvalidProviderData | ApplicationErrorCode::ProviderInternal => {
            StatusCode::BAD_GATEWAY
        }
        ApplicationErrorCode::Internal => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;
    use serde_json::{Value, json};

    use super::*;
    use crate::error::ApplicationRetryAfter;

    #[tokio::test]
    async fn provider_problem_preserves_the_code_and_rounds_up_the_retry_delay() {
        let error = ApplicationError::provider(
            ApplicationErrorCode::ProviderRateLimited,
            "Try again later.",
            "quota",
            Vec::new(),
            ApplicationRetryAdvice {
                retryable: true,
                after: Some(ApplicationRetryAfter {
                    seconds: 2,
                    nanoseconds: 1,
                }),
            },
        );
        let response = HttpError(error).into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&bytes).unwrap(),
            json!({
                "code": "provider_rate_limited",
                "message": "Try again later.",
                "fieldProblems": [],
                "providerCode": "quota",
                "retry": { "retryable": true, "afterMilliseconds": 2001 }
            })
        );
    }
}
