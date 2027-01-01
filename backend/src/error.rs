use std::panic::Location;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationErrorCode {
    ActivityNotFound,
    AuthenticationNotFound,
    CheckpointNotFound,
    ConnectionNotFound,
    DiscoveryNotFound,
    ImageNotFound,
    ItemNotFound,
    LibraryNotFound,
    MappingNotFound,
    MappingSourceNotFound,
    NotificationNotFound,
    PolicyNotFound,
    ProviderNotFound,
    ProviderSourceNotFound,
    RunNotFound,
    UserNotFound,
    SignInRequired,
    AccessDenied,
    InvalidOrigin,
    SignInRateLimited,
    InvalidRequest,
    InvalidField,
    ConnectionBusy,
    ConnectionUnavailable,
    LibrarySelectionConfirmationRequired,
    AuthenticationNotActive,
    AuthenticationSessionUnavailable,
    ImageChanged,
    ProviderAlreadyInstalled,
    ProviderInvalidInput,
    ProviderAuthenticationFailed,
    ProviderAuthorizationFailed,
    ProviderRateLimited,
    ProviderUnavailable,
    ProviderConflict,
    ProviderUnsupported,
    InvalidProviderData,
    ProviderInternal,
    MappingsChanged,
    SyncChanged,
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
            Self::ActivityNotFound => "activity_not_found",
            Self::AuthenticationNotFound => "authentication_not_found",
            Self::CheckpointNotFound => "checkpoint_not_found",
            Self::ConnectionNotFound => "connection_not_found",
            Self::DiscoveryNotFound => "discovery_not_found",
            Self::ImageNotFound => "image_not_found",
            Self::ItemNotFound => "item_not_found",
            Self::LibraryNotFound => "source_not_found",
            Self::MappingNotFound => "mapping_not_found",
            Self::MappingSourceNotFound => "mapping_source_not_found",
            Self::NotificationNotFound => "notification_not_found",
            Self::PolicyNotFound => "policy_not_found",
            Self::ProviderNotFound => "provider_not_found",
            Self::ProviderSourceNotFound => "provider_source_not_found",
            Self::RunNotFound => "run_not_found",
            Self::UserNotFound => "user_not_found",
            Self::SignInRequired => "sign_in_required",
            Self::AccessDenied => "access_denied",
            Self::InvalidOrigin => "invalid_origin",
            Self::SignInRateLimited => "sign_in_rate_limited",
            Self::InvalidRequest => "invalid_request",
            Self::InvalidField => "invalid_field",
            Self::ConnectionBusy => "connection_busy",
            Self::ConnectionUnavailable => "connection_unavailable",
            Self::LibrarySelectionConfirmationRequired => "source_selection_confirmation_required",
            Self::AuthenticationNotActive => "authentication_not_active",
            Self::AuthenticationSessionUnavailable => "authentication_session_unavailable",
            Self::ImageChanged => "catalog_publication_expired",
            Self::ProviderAlreadyInstalled => "provider_already_installed",
            Self::ProviderInvalidInput => "provider_invalid_input",
            Self::ProviderAuthenticationFailed => "provider_authentication_failed",
            Self::ProviderAuthorizationFailed => "provider_authorization_failed",
            Self::ProviderRateLimited => "provider_rate_limited",
            Self::ProviderUnavailable => "provider_unavailable",
            Self::ProviderConflict => "provider_conflict",
            Self::ProviderUnsupported => "provider_unsupported",
            Self::InvalidProviderData => "invalid_provider_data",
            Self::ProviderInternal => "provider_internal_error",
            Self::MappingsChanged => "mappings_changed",
            Self::SyncChanged => "synchronization_changed",
            Self::Internal => "internal_error",
        }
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

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ApplicationErrorCode::InvalidRequest, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ApplicationErrorCode::Internal, message)
    }

    pub fn field(
        code: ApplicationErrorCode,
        message: impl Into<String>,
        path: impl Into<String>,
        field_code: impl Into<String>,
        field_message: impl Into<String>,
    ) -> Self {
        let mut error = Self::new(code, message);
        error.field_problems.push(ApplicationFieldProblem {
            path: path.into(),
            code: field_code.into(),
            message: field_message.into(),
        });
        error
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

    pub fn provider_code(&self) -> Option<&str> {
        self.details.provider_code.as_deref()
    }

    pub fn retry(&self) -> Option<&ApplicationRetryAdvice> {
        self.details.retry.as_ref()
    }

    pub(crate) fn background_retry_seconds(&self) -> Option<i64> {
        match self.retry() {
            Some(advice) if advice.retryable => Some(
                advice
                    .after
                    .as_ref()
                    .map_or(0, |delay| delay.seconds + i64::from(delay.nanoseconds > 0)),
            ),
            None if self.code == ApplicationErrorCode::ProviderUnavailable => Some(0),
            _ => None,
        }
    }

    pub fn take_provider_code(&mut self) -> Option<String> {
        self.details.provider_code.take()
    }

    pub fn take_retry(&mut self) -> Option<ApplicationRetryAdvice> {
        self.details.retry.take()
    }
}

impl From<getrandom::Error> for ApplicationError {
    fn from(error: getrandom::Error) -> Self {
        tracing::error!(%error, "random generation failed");
        Self::internal("Trakkin couldn't create a secure random value.")
    }
}

impl From<sqlx::Error> for ApplicationError {
    #[track_caller]
    fn from(error: sqlx::Error) -> Self {
        // PostgreSQL diagnostics can include values from a rejected account or credential row.
        if let Some(database) = error.as_database_error() {
            tracing::error!(sqlstate = ?database.code(), location = %Location::caller(), "database operation failed");
        } else {
            tracing::error!(%error, location = %Location::caller(), "database operation failed");
        }
        Self::internal("Trakkin couldn't read or save its data. Try again.")
    }
}
