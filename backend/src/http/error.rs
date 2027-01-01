use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use utoipa::ToSchema;

use super::dto::scalars::Signed64;
use crate::error::{
    ApplicationError, ApplicationErrorCode, ApplicationFieldProblem, ApplicationRetryAdvice,
    ApplicationRetryAfter,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A failed request. Use `code` to decide how to handle it and `message` to explain it to the user."
)]
pub struct ErrorResponse {
    pub code: String,
    pub message: String,
    #[doc = "Validation errors tied to individual inputs. Empty for errors that affect the whole request."]
    pub field_problems: Vec<FieldProblemResponse>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[doc = "The provider's own error code, when available."]
    pub provider_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry: Option<RetryAdviceResponse>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "A validation problem with one request field.")]
pub struct FieldProblemResponse {
    #[doc = "Field path in the request, for example `schedule.expression`."]
    pub path: String,
    #[doc = "Machine-readable reason for rejecting the field."]
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The provider's advice about another attempt. Check the outcome of a write before resending it."
)]
pub struct RetryAdviceResponse {
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[doc = "How long to wait before trying again."]
    pub after: Option<RetryAfterResponse>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "A relative delay. Add the nanoseconds to the whole seconds.")]
pub struct RetryAfterResponse {
    pub seconds: Signed64,
    pub nanoseconds: i32,
}

#[derive(Debug)]
pub struct HttpError(pub ApplicationError);

pub struct JsonBody<T>(pub T);

pub struct ApiPath<T>(pub T);

pub struct ApiQuery<T>(pub T);

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct HttpFailureContext {
    code: &'static str,
    message: String,
}

impl<S, T> axum::extract::FromRequest<S> for JsonBody<T>
where
    S: Send + Sync,
    T: serde::de::DeserializeOwned + Send,
{
    type Rejection = HttpError;

    async fn from_request(
        request: axum::extract::Request,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        let Json(value) = Json::<T>::from_request(request, state)
            .await
            .map_err(|_| HttpError::invalid_request("request body is invalid"))?;
        Ok(Self(value))
    }
}

impl<S, T> axum::extract::FromRequestParts<S> for ApiPath<T>
where
    S: Send + Sync,
    T: serde::de::DeserializeOwned + Send,
{
    type Rejection = HttpError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        let axum::extract::Path(value) = axum::extract::Path::<T>::from_request_parts(parts, state)
            .await
            .map_err(|_| HttpError::invalid_request("path parameters are invalid"))?;
        Ok(Self(value))
    }
}

impl<S, T> axum::extract::FromRequestParts<S> for ApiQuery<T>
where
    S: Send + Sync,
    T: serde::de::DeserializeOwned + Send,
{
    type Rejection = HttpError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        let axum::extract::Query(value) =
            axum::extract::Query::<T>::from_request_parts(parts, state)
                .await
                .map_err(|_| HttpError::invalid_request("query parameters are invalid"))?;
        Ok(Self(value))
    }
}

impl HttpFailureContext {
    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl HttpError {
    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            message,
        ))
    }

    pub fn invalid_field(
        path: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self(ApplicationError::field(
            ApplicationErrorCode::InvalidField,
            "request contains invalid fields",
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

    pub fn not_found() -> Self {
        Self(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "route was not found",
        ))
    }

    pub fn method_not_allowed() -> Self {
        Self(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "method is not allowed for this route",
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
        let code = error.code;
        let status = status(code);
        let provider_code = error.take_provider_code();
        let retry = error.take_retry();
        let failure_context = HttpFailureContext {
            code: code.as_str(),
            message: error.message.clone(),
        };
        let response = ErrorResponse {
            code: code.as_str().to_owned(),
            message: error.message,
            field_problems: error
                .field_problems
                .into_iter()
                .map(FieldProblemResponse::from)
                .collect(),
            provider_code,
            retry: retry.map(RetryAdviceResponse::from),
        };
        let mut response = (status, Json(response)).into_response();
        response.extensions_mut().insert(failure_context);
        response
    }
}

impl From<ApplicationRetryAdvice> for RetryAdviceResponse {
    fn from(advice: ApplicationRetryAdvice) -> Self {
        Self {
            retryable: advice.retryable,
            after: advice.after.map(RetryAfterResponse::from),
        }
    }
}

impl From<ApplicationRetryAfter> for RetryAfterResponse {
    fn from(after: ApplicationRetryAfter) -> Self {
        Self {
            seconds: Signed64(after.seconds),
            nanoseconds: after.nanoseconds,
        }
    }
}

impl From<ApplicationFieldProblem> for FieldProblemResponse {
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
