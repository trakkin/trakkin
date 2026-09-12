use thiserror::Error;

use crate::error::{ApplicationError, ApplicationErrorCode, IntoApplicationError};

#[derive(Debug, Error)]
pub enum ConnectionPersistenceError {
    #[error("connection does not exist")]
    ConnectionNotFound,
    #[error("connection configuration is invalid")]
    InvalidConnection,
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

impl IntoApplicationError for ConnectionPersistenceError {
    fn into_application_error(self) -> ApplicationError {
        match self {
            Self::ConnectionNotFound => ApplicationError::new(
                ApplicationErrorCode::ConnectionNotFound,
                "connection was not found",
            ),
            Self::InvalidConnection => ApplicationError::new(
                ApplicationErrorCode::InvalidRequest,
                "connection configuration is invalid",
            ),
            Self::Encryption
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
