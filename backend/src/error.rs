use std::io;

use trakkin_provider_sdk::{Code, Status};

use crate::{mappings::MappingError, storage::connections::ConnectionPersistenceError};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    InvalidRequest(&'static str),
    #[error(transparent)]
    Connection(#[from] ConnectionPersistenceError),
    #[error(transparent)]
    Mappings(#[from] MappingError),
    #[error("provider `{0}` is not installed")]
    ProviderNotFound(String),
    #[error("the provider did not start: {0}")]
    ProviderStart(#[from] io::Error),
    #[error("{}", .0.message())]
    Provider(#[from] Status),
}

impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "invalid_request",
            Self::Connection(ConnectionPersistenceError::ConnectionNotFound) => {
                "connection_not_found"
            }
            Self::Connection(_) => "internal",
            Self::Mappings(_) => "invalid_mappings",
            Self::ProviderNotFound(_) => "provider_not_found",
            Self::ProviderStart(_) => "provider_unavailable",
            Self::Provider(status) => match status.code() {
                Code::NotFound => "not_found",
                Code::InvalidArgument => "provider_rejected_settings",
                Code::Unimplemented => "provider_unsupported",
                Code::Unauthenticated => "provider_authentication_failed",
                Code::ResourceExhausted => "provider_rate_limited",
                Code::Unavailable => "provider_unavailable",
                _ => "provider_error",
            },
        }
    }
}
