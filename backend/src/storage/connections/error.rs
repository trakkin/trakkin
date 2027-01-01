use thiserror::Error;

use crate::error::{ApplicationError, ApplicationErrorCode};

#[derive(Debug, Error)]
pub enum ConnectionError {
    #[error("connection was not found")]
    NotFound,
    #[error("connection has unfinished work")]
    Busy,
    #[error("another user is connected to this account")]
    AccountTaken,
    #[error("the provider changed during the operation")]
    ProviderChanged,
    #[error("the discovery was replaced or cancelled")]
    DiscoveryReplaced,
    #[error("the selection contains duplicate, removed or unknown libraries")]
    InvalidSelection,
    #[error("the selection interrupts sync policies")]
    SyncImpact(Vec<String>),
    #[error("the sign-in belongs to another connection")]
    AuthenticationMismatch,
    #[error("the sign-in is not active")]
    AuthenticationNotActive,
    #[error("the connection was not disabled before its deletion")]
    DeletionNotStarted,
    #[error("the provider reported the same {0} twice")]
    DuplicateProviderKey(&'static str),
    #[error("the provider reported a library of an unknown account")]
    UnknownLibraryAccount,
    #[error("the provider's credentials are newer than the stored ones")]
    UnknownCredentials,
    #[error("secret encryption failed")]
    Encryption,
    #[error("secret decryption failed")]
    Decryption,
    #[error("secret encryption version {0} is unsupported")]
    UnsupportedEncryptionVersion(i32),
    #[error("random generation failed: {0}")]
    Random(#[from] getrandom::Error),
    #[error("database operation failed: {0}")]
    Database(#[from] sqlx::Error),
}

impl From<ConnectionError> for ApplicationError {
    #[track_caller]
    fn from(error: ConnectionError) -> Self {
        match error {
            ConnectionError::NotFound => Self::new(
                ApplicationErrorCode::ConnectionNotFound,
                "This connection doesn't exist any more.",
            ),
            ConnectionError::Busy => Self::new(
                ApplicationErrorCode::ConnectionBusy,
                "Trakkin is still working with this connection. Try again when it has finished.",
            ),
            ConnectionError::AccountTaken => Self::new(
                ApplicationErrorCode::ProviderConflict,
                "Another user of this server is already connected to this account.",
            ),
            ConnectionError::ProviderChanged => Self::new(
                ApplicationErrorCode::ProviderConflict,
                "The provider changed in the meantime. Try again.",
            ),
            ConnectionError::DiscoveryReplaced => Self::new(
                ApplicationErrorCode::DiscoveryNotFound,
                "This search for libraries was replaced or cancelled.",
            ),
            ConnectionError::InvalidSelection => Self::invalid(
                "The selection contains a library that is no longer available. Reload the \
                 libraries and choose again.",
            ),
            ConnectionError::SyncImpact(policies) => Self::new(
                ApplicationErrorCode::LibrarySelectionConfirmationRequired,
                format!("Affected policies: {}.", policies.join(", ")),
            ),
            ConnectionError::Random(error) => error.into(),
            ConnectionError::Database(error) => error.into(),
            error => {
                tracing::error!(%error, "connection operation failed");
                Self::internal("Trakkin couldn't update this connection. Try again.")
            }
        }
    }
}
