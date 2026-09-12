use std::{io, time::Duration};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationErrorCode {
    InvalidRequest,
    ConnectionNotFound,
    ProviderNotFound,
    SourceNotFound,
    SourceNotScanned,
    ItemNotFound,
    MappingSourceNotFound,
    MappingSourceExists,
    InvalidMappings,
    PolicyNotFound,
    RunNotFound,
    RunInProgress,
    RunNotAwaitingReview,
    WriteNotFound,
    ProviderInvalidInput,
    ProviderAuthenticationFailed,
    ProviderAuthorizationFailed,
    ProviderRateLimited,
    ProviderUnavailable,
    ProviderConflict,
    ProviderUnsupported,
    InvalidProviderData,
    ProviderInternal,
    Internal,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationFieldProblem {
    pub path: String,
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationRetryAfter {
    pub seconds: i64,
    pub nanoseconds: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationRetryAdvice {
    pub retryable: bool,
    pub after: Option<ApplicationRetryAfter>,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct ApplicationError {
    pub code: ApplicationErrorCode,
    pub message: String,
    pub field_problems: Vec<ApplicationFieldProblem>,
    details: Box<ApplicationErrorDetails>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct ApplicationErrorDetails {
    provider_code: Option<String>,
    retry: Option<ApplicationRetryAdvice>,
}

impl ApplicationErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::ConnectionNotFound => "connection_not_found",
            Self::ProviderNotFound => "provider_not_found",
            Self::SourceNotFound => "source_not_found",
            Self::SourceNotScanned => "source_not_scanned",
            Self::ItemNotFound => "item_not_found",
            Self::MappingSourceNotFound => "mapping_source_not_found",
            Self::MappingSourceExists => "mapping_source_exists",
            Self::InvalidMappings => "invalid_mappings",
            Self::PolicyNotFound => "policy_not_found",
            Self::RunNotFound => "run_not_found",
            Self::RunInProgress => "run_in_progress",
            Self::RunNotAwaitingReview => "run_not_awaiting_review",
            Self::WriteNotFound => "write_not_found",
            Self::ProviderInvalidInput => "provider_invalid_input",
            Self::ProviderAuthenticationFailed => "provider_authentication_failed",
            Self::ProviderAuthorizationFailed => "provider_authorization_failed",
            Self::ProviderRateLimited => "provider_rate_limited",
            Self::ProviderUnavailable => "provider_unavailable",
            Self::ProviderConflict => "provider_conflict",
            Self::ProviderUnsupported => "provider_unsupported",
            Self::InvalidProviderData => "invalid_provider_data",
            Self::ProviderInternal => "provider_internal_error",
            Self::Internal => "internal_error",
        }
    }
}

impl From<io::Error> for ApplicationError {
    fn from(error: io::Error) -> Self {
        Self::new(
            ApplicationErrorCode::ProviderUnavailable,
            format!("the provider did not start: {error}"),
        )
    }
}

impl ApplicationError {
    pub fn new(code: ApplicationErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            field_problems: Vec::new(),
            details: Box::default(),
        }
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self {
            code: ApplicationErrorCode::Internal,
            message: message.into(),
            field_problems: Vec::new(),
            details: Box::default(),
        }
    }

    pub fn provider(
        code: ApplicationErrorCode,
        message: impl Into<String>,
        provider_code: impl Into<String>,
        field_problems: Vec<ApplicationFieldProblem>,
        retry: ApplicationRetryAdvice,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            field_problems,
            details: Box::new(ApplicationErrorDetails {
                provider_code: Some(provider_code.into()),
                retry: Some(retry),
            }),
        }
    }

    pub fn is_temporary(&self) -> bool {
        self.details.retry.as_ref().map_or(
            self.code == ApplicationErrorCode::ProviderUnavailable,
            |advice| advice.retryable,
        )
    }

    pub fn retry_after(&self) -> Option<Duration> {
        let after = self.details.retry.as_ref()?.after.as_ref()?;
        Some(Duration::new(
            after.seconds.unsigned_abs(),
            after.nanoseconds.unsigned_abs(),
        ))
    }

    pub fn take_provider_code(&mut self) -> Option<String> {
        self.details.provider_code.take()
    }

    pub fn take_retry(&mut self) -> Option<ApplicationRetryAdvice> {
        self.details.retry.take()
    }
}
