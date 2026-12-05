pub use trakkin_provider_sdk::{
    common::Failure as AdapterCallError,
    control::model::{
        AuthenticationMethod as AdapterAuthenticationMethod,
        AuthenticationProgress as AdapterAuthenticationStep, ConfigurationValue as AdapterSetting,
        DiscoverSourcesResult as DiscoveredAdapterSources, FailureKind as AdapterFailureCategory,
        FieldProblem as AdapterFieldProblem, Key as AdapterKey,
        OpenConnectionResult as OpenedAdapterConnection, SecretPatch as AdapterSecretPatch,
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

pub type AdapterConfiguration = model::ConnectionConfiguration<model::Secrets>;
pub type AdapterConnectionDescription = Vec<model::ConfigurationField>;
pub type AdapterConnectionValidation = Vec<AdapterFieldProblem>;

pub type StartAdapterAuthentication = model::StartAuthenticationRequest<model::Secrets>;
pub type ContinueAdapterAuthentication = model::ContinueAuthenticationRequest<model::Secrets>;
pub type CancelAdapterAuthentication = model::CancelAuthenticationRequest<model::Secrets>;

pub struct AdapterConnectionSchema {
    pub description: AdapterConnectionDescription,
    pub authentication_methods: Vec<AdapterAuthenticationMethod>,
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AdapterAssetOwner {
    Connection,
    Source(AdapterKey),
    Item {
        source: AdapterKey,
        item: AdapterKey,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadAdapterAsset {
    pub owner: AdapterAssetOwner,
    pub asset_key: AdapterKey,
    pub maximum_bytes: u64,
    pub allowed_content_types: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterBinaryAsset {
    pub content: Vec<u8>,
    pub content_type: String,
    pub full_length: u64,
    pub sha256_digest: Vec<u8>,
    pub cache_control: String,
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

    fn take_session(&mut self) -> trakkin_provider_sdk::control::Session;

    fn installation_id(&self) -> Option<uuid::Uuid>;

    async fn health(&mut self) -> Result<model::Health, Self::Error>;

    fn connection_schema(
        &self,
    ) -> BoxFuture<'static, Result<AdapterOperationResult<AdapterConnectionSchema>, Self::Error>>;

    async fn validate_connection(
        &mut self,
        configuration: AdapterConfiguration,
    ) -> Result<AdapterOperationResult<AdapterConnectionValidation>, Self::Error>;

    async fn start_authentication(
        &mut self,
        command: StartAdapterAuthentication,
    ) -> Result<AdapterOperationResult<AdapterAuthenticationStep>, Self::Error>;

    async fn continue_authentication(
        &mut self,
        command: ContinueAdapterAuthentication,
    ) -> Result<AdapterOperationResult<AdapterAuthenticationStep>, Self::Error>;

    async fn cancel_authentication(
        &mut self,
        command: CancelAdapterAuthentication,
    ) -> Result<AdapterOperationResult<()>, Self::Error>;

    async fn open_connection(
        &mut self,
        configuration: AdapterConfiguration,
    ) -> Result<AdapterOperationResult<OpenedAdapterConnection>, Self::Error>;

    async fn discover_sources(
        &mut self,
    ) -> Result<AdapterOperationResult<DiscoveredAdapterSources>, Self::Error>;

    async fn read_asset(
        &mut self,
        command: ReadAdapterAsset,
    ) -> Result<AdapterOperationResult<AdapterBinaryAsset>, Self::Error>;

    async fn retire(self) -> Result<AdapterRetirement, Self::Error>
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
