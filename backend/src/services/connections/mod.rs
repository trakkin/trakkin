mod coordinator;
pub mod discovery;
mod service;

pub use coordinator::ConnectionCoordinator;
pub use service::ConnectionService;

use std::{collections::HashSet, future::Future, pin::Pin};

use time::OffsetDateTime;
use trakkin_provider_sdk::control::model::Secrets;
use uuid::Uuid;

use crate::{
    adapters::contract::{
        AdapterAuthenticationMethod, AdapterAuthenticationStep, AdapterConfiguration,
        AdapterConnectionDescription, AdapterConnectionValidation, AdapterSecret,
        AdapterSecretPatch, AdapterSetting, AdapterSourceAvailability, AdapterTerm,
        DiscoveredAdapterSources, OpenedAdapterConnection,
    },
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
};

pub type ConnectionFuture<'a, T, E> = Pin<Box<dyn Future<Output = Result<T, E>> + Send + 'a>>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateConnection {
    pub user_id: Uuid,
    pub connection_id: Uuid,
    pub provider_id: String,
    pub display_name: String,
    pub settings: Vec<AdapterSetting>,
    pub secrets: Vec<AdapterSecret>,
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredConnection {
    pub secret_revision: i64,
    pub connection_id: Uuid,
    pub provider_id: String,
    pub status: ConnectionStatus,
    pub settings: Vec<AdapterSetting>,
    pub secrets: Vec<AdapterSecret>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionStatus {
    Pending,
    Ready,
    Unavailable,
    Disabled,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConnectionSummary {
    pub user_id: Uuid,
    pub connection_id: Uuid,
    pub provider_id: String,
    pub display_name: String,
    pub status: ConnectionStatus,
    pub checks: ConnectionChecks,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenameConnection {
    pub connection_id: Uuid,
    pub display_name: String,
    pub renamed_at: OffsetDateTime,
}

/// How Trakkin notices changes on its own. With neither, it waits for a request or a webhook.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConnectionChecks {
    pub follow: bool,
    pub timer: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangeConnectionChecks {
    pub connection_id: Uuid,
    pub checks: ConnectionChecks,
    pub changed_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconfigureConnection {
    pub connection_id: Uuid,
    pub settings: Vec<AdapterSetting>,
    pub secret_patches: Vec<AdapterSecretPatch>,
    pub reconfigured_at: OffsetDateTime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ConnectionConfigurationError {
    #[error("connection {0} key is empty")]
    EmptyKey(&'static str),
    #[error("connection {0} key is duplicated")]
    DuplicateKey(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionSourceSummary {
    pub source_id: Uuid,
    pub included: bool,
    pub account_id: Uuid,
    pub account_display_name: String,
    pub display_name: String,
    pub icon: bool,
    pub kind: AdapterTerm,
    pub availability: AdapterSourceAvailability,
}

#[derive(Default)]
pub struct SourceSelection {
    pub source_ids: Vec<Uuid>,
    pub confirm_synchronization_impact: bool,
    pub scan: bool,
}

pub struct ConnectionDirectoryEntry {
    pub connection: ConnectionSummary,
    pub icon: bool,
    pub provider_name: Option<String>,
    pub provider_icon: bool,
    pub discovery_error: Option<String>,
    pub retry_at: Option<i64>,
    pub sources: Vec<ConnectionSourceSummary>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConnectionDeletionImpact {
    pub connection_id: Uuid,
    pub source_count: i64,
    pub discovery_count: i64,
    pub active_discovery_count: i64,
    pub authentication_session_count: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BeginConnectionDeletion {
    pub connection_id: Uuid,
    pub forget: bool,
    pub disabled_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FinishConnectionDeletion {
    pub connection_id: Uuid,
    pub forget: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PublishConnectionSnapshot {
    pub connection_id: Uuid,
    pub expected_artifact: Option<Uuid>,
    pub discovery_id: Option<Uuid>,
    pub opened: OpenedAdapterConnection,
    pub discovered: DiscoveredAdapterSources,
    pub published_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarkConnectionUnavailable {
    pub connection_id: Uuid,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SaveAuthenticationStep {
    pub expected_artifact: Option<Uuid>,
    pub authentication_id: Uuid,
    pub connection_id: Uuid,
    pub method: String,
    pub step: AdapterAuthenticationStep,
    pub expires_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredAuthenticationSession {
    pub authentication_id: Uuid,
    pub connection_id: Uuid,
    pub provider_authentication_id: String,
    pub method: String,
    pub active: bool,
    pub expires_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarkAuthenticationCancelled {
    pub authentication_id: Uuid,
    pub connection_id: Uuid,
    pub expected_artifact: Uuid,
    pub cancelled_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct OpenConnection {
    pub discovery_id: Uuid,
    pub opened_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InspectConnection {
    pub connection_id: Uuid,
    pub process_instance_id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionInspection {
    pub description: AdapterConnectionDescription,
    pub validation: AdapterConnectionValidation,
    pub authentication_methods: Vec<AdapterAuthenticationMethod>,
    pub settings: Vec<AdapterSetting>,
    pub configured_secret_keys: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StartConnectionAuthentication {
    pub authentication_id: Uuid,
    pub connection_id: Uuid,
    pub process_instance_id: String,
    pub method: String,
    pub values: Vec<AdapterSetting>,
    pub expires_at: OffsetDateTime,
    pub started_at: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StartedConnectionAuthentication {
    pub authentication_id: Uuid,
    pub step: AdapterAuthenticationStep,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContinueConnectionAuthentication {
    pub authentication_id: Uuid,
    pub connection_id: Uuid,
    pub values: Vec<AdapterSetting>,
    pub expires_at: OffsetDateTime,
    pub continued_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CancelConnectionAuthentication {
    pub authentication_id: Uuid,
    pub connection_id: Uuid,
    pub cancelled_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpenedConnection {
    pub connection_id: Uuid,
    pub account_count: usize,
    pub source_count: usize,
    pub replaced_session: bool,
}

pub trait ConnectionInteraction: Send + Sync {
    fn inspect_connection(
        &self,
        user_id: Uuid,
        command: InspectConnection,
    ) -> ConnectionFuture<'_, ConnectionInspection, ApplicationError>;

    fn start_connection_authentication(
        &self,
        user_id: Uuid,
        command: StartConnectionAuthentication,
    ) -> ConnectionFuture<'_, StartedConnectionAuthentication, ApplicationError>;

    fn continue_connection_authentication(
        &self,
        user_id: Uuid,
        command: ContinueConnectionAuthentication,
    ) -> ConnectionFuture<'_, AdapterAuthenticationStep, ApplicationError>;

    fn cancel_connection_authentication(
        &self,
        user_id: Uuid,
        command: CancelConnectionAuthentication,
    ) -> ConnectionFuture<'_, (), ApplicationError>;
}

impl StoredConnection {
    pub(crate) fn configuration(&self) -> AdapterConfiguration {
        AdapterConfiguration {
            settings: self.settings.clone(),
            credentials: self.credentials(),
        }
    }

    fn credentials(&self) -> Secrets {
        Secrets {
            revision: self.secret_revision,
            values: self.secrets.clone(),
        }
    }
}

impl IntoApplicationError for ConnectionConfigurationError {
    fn into_application_error(self) -> ApplicationError {
        ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "connection configuration is invalid",
        )
    }
}

pub fn validate_named_values<'a>(
    values: impl IntoIterator<Item = &'a str>,
    resource: &'static str,
) -> Result<(), ConnectionConfigurationError> {
    let mut seen = HashSet::new();
    for value in values {
        if value.is_empty() {
            return Err(ConnectionConfigurationError::EmptyKey(resource));
        }
        if !seen.insert(value) {
            return Err(ConnectionConfigurationError::DuplicateKey(resource));
        }
    }
    Ok(())
}

impl ReconfigureConnection {
    pub fn validate(&self) -> Result<(), ConnectionConfigurationError> {
        validate_named_values(
            self.settings.iter().map(|setting| setting.key.as_str()),
            "setting",
        )?;
        validate_named_values(
            self.secret_patches.iter().map(|patch| patch.key()),
            "secret patch",
        )
    }
}
