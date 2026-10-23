use thiserror::Error;

use crate::{
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    services::connections::ConnectionConfigurationError,
};

#[derive(Debug, Error)]
pub enum ConnectionPersistenceError {
    #[error("This account is already connected by another user")]
    AccountOwnerConflict,
    #[error("provider changed during the connection operation")]
    ProviderDeploymentChanged,
    #[error("source discovery no longer owns publication")]
    DiscoveryOwnershipLost,
    #[error("connection does not exist")]
    ConnectionNotFound,
    #[error("connection has active durable tasks")]
    ConnectionBusy,
    #[error("connection deletion was not fenced")]
    DeletionNotFenced,
    #[error("connection configuration is invalid")]
    InvalidConnection,
    #[error("source selection contains duplicate, removed, or unknown sources")]
    InvalidSourceSelection,
    #[error("confirm the selection to disable the affected sync policies")]
    SynchronizationImpactConfirmation(Vec<String>),
    #[error("connection {0} key is empty")]
    EmptyKey(&'static str),
    #[error("connection {0} key is duplicated")]
    DuplicateKey(&'static str),
    #[error("provider {0} key is duplicated")]
    DuplicateProviderKey(&'static str),
    #[error("source references an account absent from the open snapshot")]
    UnknownSourceAccount,
    #[error("stored connection setting is invalid")]
    InvalidSettingValue,
    #[error("authentication session is invalid")]
    InvalidAuthenticationSession,
    #[error("authentication session belongs to another connection")]
    AuthenticationConnectionMismatch,
    #[error("authentication session is not active")]
    AuthenticationNotActive,
    #[error("secret encryption failed")]
    Encryption,
    #[error("secret decryption failed")]
    Decryption,
    #[error("stored secret nonce length is invalid")]
    InvalidNonceLength,
    #[error("stored secret encryption version {0} is unsupported")]
    UnsupportedEncryptionVersion(i32),
    #[error("secure random generation failed: {0}")]
    Random(#[from] getrandom::Error),
    #[error("connection database operation failed: {0}")]
    Database(#[from] sqlx::Error),
}

impl From<ConnectionConfigurationError> for ConnectionPersistenceError {
    fn from(error: ConnectionConfigurationError) -> Self {
        match error {
            ConnectionConfigurationError::EmptyKey(resource) => Self::EmptyKey(resource),
            ConnectionConfigurationError::DuplicateKey(resource) => Self::DuplicateKey(resource),
        }
    }
}

impl IntoApplicationError for ConnectionPersistenceError {
    fn into_application_error(self) -> ApplicationError {
        match self {
            Self::AccountOwnerConflict => {
                ApplicationError::new(ApplicationErrorCode::ProviderConflict, self.to_string())
            }
            Self::ProviderDeploymentChanged => ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "provider changed during the connection operation",
            ),
            Self::DiscoveryOwnershipLost => ApplicationError::new(
                ApplicationErrorCode::DiscoveryNotFound,
                "source discovery was not found",
            ),
            Self::ConnectionNotFound => ApplicationError::new(
                ApplicationErrorCode::ConnectionNotFound,
                "connection was not found",
            ),
            Self::ConnectionBusy => ApplicationError::new(
                ApplicationErrorCode::ConnectionBusy,
                "connection has active tasks",
            ),
            Self::InvalidSourceSelection => ApplicationError::new(
                ApplicationErrorCode::InvalidRequest,
                "source selection contains duplicate, removed, or unknown sources",
            ),
            Self::SynchronizationImpactConfirmation(policies) => ApplicationError::new(
                ApplicationErrorCode::SourceSelectionConfirmationRequired,
                format!("Affected policies: {}.", policies.join(", ")),
            ),
            Self::InvalidConnection | Self::EmptyKey(_) | Self::DuplicateKey(_) => {
                ApplicationError::new(
                    ApplicationErrorCode::InvalidRequest,
                    "connection configuration is invalid",
                )
            }
            Self::DuplicateProviderKey(_)
            | Self::DeletionNotFenced
            | Self::UnknownSourceAccount
            | Self::InvalidSettingValue
            | Self::InvalidAuthenticationSession
            | Self::AuthenticationConnectionMismatch
            | Self::AuthenticationNotActive
            | Self::Encryption
            | Self::Decryption
            | Self::InvalidNonceLength
            | Self::UnsupportedEncryptionVersion(_)
            | Self::Random(_)
            | Self::Database(_) => ApplicationError::new(
                ApplicationErrorCode::Internal,
                "connection operation failed",
            ),
        }
    }
}
