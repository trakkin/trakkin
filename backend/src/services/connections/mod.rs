mod coordinator;
pub mod discovery;
mod service;

pub use coordinator::ConnectionCoordinator;
pub use service::ConnectionService;

use std::collections::HashSet;

use time::OffsetDateTime;
use trakkin_provider_sdk::control::model::Secrets;
use uuid::Uuid;

use crate::{
    adapters::contract::{
        AdapterConfiguration, AdapterConnectionDescription, AdapterConnectionValidation,
        AdapterSecret, AdapterSecretPatch, AdapterSetting, AdapterSourceAvailability, AdapterTerm,
        DiscoveredAdapterSources, OpenedAdapterConnection,
    },
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateConnection {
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
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConnectionSummary {
    pub connection_id: Uuid,
    pub provider_id: String,
    pub display_name: String,
    pub status: ConnectionStatus,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenameConnection {
    pub connection_id: Uuid,
    pub display_name: String,
    pub renamed_at: OffsetDateTime,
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
    pub kind: AdapterTerm,
    pub availability: AdapterSourceAvailability,
}

pub struct ConnectionDirectoryEntry {
    pub connection: ConnectionSummary,
    pub sources: Vec<ConnectionSourceSummary>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PublishConnectionSnapshot {
    pub connection_id: Uuid,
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
    pub settings: Vec<AdapterSetting>,
    pub configured_secret_keys: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpenedConnection {
    pub connection_id: Uuid,
    pub account_count: usize,
    pub source_count: usize,
    pub replaced_session: bool,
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
