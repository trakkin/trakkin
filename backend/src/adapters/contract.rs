pub use trakkin_provider_sdk::{
    common::Failure as AdapterCallError,
    control::model::{
        ConfigurationValue as AdapterSetting, DiscoverSourcesResult as DiscoveredAdapterSources,
        FailureKind as AdapterFailureCategory, FieldProblem as AdapterFieldProblem,
        Key as AdapterKey, OpenConnectionResult as OpenedAdapterConnection,
        SecretValue as AdapterSecret, SourceAvailability as AdapterSourceAvailability,
        Term as AdapterTerm,
    },
};

use futures_util::future::BoxFuture;
use trakkin_provider_sdk::control::model;

use crate::error::{
    ApplicationError, ApplicationErrorCode, ApplicationFieldProblem, ApplicationRetryAdvice,
    ApplicationRetryAfter, IntoApplicationError,
};

pub type AdapterOperationResult<T> = Result<T, AdapterCallError>;

pub type AdapterConfiguration = model::ConnectionConfiguration;
pub type AdapterConnectionDescription = Vec<model::ConfigurationField>;
pub type AdapterConnectionValidation = Vec<AdapterFieldProblem>;

#[derive(Clone, Eq, PartialEq)]
pub enum AdapterSecretPatch {
    Set { key: String, value: Vec<u8> },
    Remove { key: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LaunchAdapter {
    pub provider_id: String,
    pub process_instance_id: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterIdentity {
    pub provider_id: String,
    pub process_instance_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdapterRetirement {
    Graceful,
    Forced,
}

#[trait_variant::make(Send)]
pub trait AdapterLauncher: Sync {
    type Session: AdapterSession<Error = Self::Error>;
    type Error;

    async fn launch(&self, command: LaunchAdapter) -> Result<Self::Session, Self::Error>;
}

#[trait_variant::make(Send)]
pub trait AdapterSession {
    type Error;

    fn identity(&self) -> &AdapterIdentity;

    async fn health(&mut self) -> Result<model::Health, Self::Error>;

    fn describe_connection(
        &self,
    ) -> BoxFuture<'static, Result<AdapterOperationResult<AdapterConnectionDescription>, Self::Error>>;

    async fn validate_connection(
        &mut self,
        configuration: AdapterConfiguration,
    ) -> Result<AdapterOperationResult<AdapterConnectionValidation>, Self::Error>;

    async fn open_connection(
        &mut self,
        configuration: AdapterConfiguration,
    ) -> Result<AdapterOperationResult<OpenedAdapterConnection>, Self::Error>;

    async fn discover_sources(
        &mut self,
    ) -> Result<AdapterOperationResult<DiscoveredAdapterSources>, Self::Error>;

    async fn retire(self) -> Result<AdapterRetirement, Self::Error>
    where
        Self: Sized;
}

impl AdapterSecretPatch {
    pub fn key(&self) -> &str {
        match self {
            Self::Set { key, .. } | Self::Remove { key } => key,
        }
    }
}

impl std::fmt::Debug for AdapterSecretPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Set { key, .. } => f
                .debug_struct("Set")
                .field("key", key)
                .finish_non_exhaustive(),
            Self::Remove { key } => f.debug_struct("Remove").field("key", key).finish(),
        }
    }
}

impl IntoApplicationError for AdapterCallError {
    fn into_application_error(self) -> ApplicationError {
        let code = match self.kind {
            AdapterFailureCategory::InvalidInput => ApplicationErrorCode::ProviderInvalidInput,
            AdapterFailureCategory::Authentication => {
                ApplicationErrorCode::ProviderAuthenticationFailed
            }
            AdapterFailureCategory::Permission => ApplicationErrorCode::ProviderAuthorizationFailed,
            AdapterFailureCategory::RateLimited => ApplicationErrorCode::ProviderRateLimited,
            AdapterFailureCategory::Unavailable => ApplicationErrorCode::ProviderUnavailable,
            AdapterFailureCategory::Conflict => ApplicationErrorCode::ProviderConflict,
            AdapterFailureCategory::Unsupported => ApplicationErrorCode::ProviderUnsupported,
            AdapterFailureCategory::InvalidData => ApplicationErrorCode::InvalidProviderData,
            AdapterFailureCategory::Internal => ApplicationErrorCode::ProviderInternal,
        };
        let retry_after = self.retry.delay().map(|delay| ApplicationRetryAfter {
            seconds: delay.as_secs() as i64,
            nanoseconds: delay.subsec_nanos() as i32,
        });
        ApplicationError::provider(
            code,
            self.message,
            self.code,
            self.field_problems
                .into_iter()
                .map(|problem| ApplicationFieldProblem {
                    path: problem.path,
                    code: problem.code,
                    message: problem.message,
                })
                .collect(),
            ApplicationRetryAdvice {
                retryable: self.retry.is_retryable(),
                after: retry_after,
            },
        )
    }
}
