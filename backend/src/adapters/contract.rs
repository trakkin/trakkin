pub use trakkin_provider_sdk::{
    Failure as AdapterCallError, FailureKind as AdapterFailureCategory,
};

use std::collections::BTreeMap;

use futures_util::future::BoxFuture;
use trakkin_provider_sdk::{ConfigurationField, Source};

use crate::error::{
    ApplicationError, ApplicationErrorCode, ApplicationFieldProblem, ApplicationRetryAdvice,
    ApplicationRetryAfter, IntoApplicationError,
};

pub type AdapterOperationResult<T> = Result<T, AdapterCallError>;

pub type AdapterConnectionDescription = Vec<ConfigurationField>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LaunchAdapter {
    pub provider_id: String,
    pub process_instance_id: String,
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

    fn describe_connection(
        &self,
    ) -> BoxFuture<'static, Result<AdapterOperationResult<AdapterConnectionDescription>, Self::Error>>;

    async fn open_connection(
        &mut self,
        settings: BTreeMap<String, String>,
    ) -> Result<AdapterOperationResult<()>, Self::Error>;

    async fn discover_sources(
        &mut self,
    ) -> Result<AdapterOperationResult<Vec<Source>>, Self::Error>;

    async fn retire(self) -> Result<(), Self::Error>
    where
        Self: Sized;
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
            AdapterFailureCategory::Internal | AdapterFailureCategory::Unspecified => {
                ApplicationErrorCode::ProviderInternal
            }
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
