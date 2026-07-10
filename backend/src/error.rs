use std::io;

use trakkin_provider_sdk::{Code, Status};

use crate::mappings::MappingError;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("connection `{0}` does not exist")]
    ConnectionNotFound(String),
    #[error(transparent)]
    Mappings(#[from] MappingError),
    #[error("the provider did not start: {0}")]
    ProviderStart(#[from] io::Error),
    #[error("{}", .0.message())]
    Provider(#[from] Status),
}

impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ConnectionNotFound(_) => "connection_not_found",
            Self::Mappings(_) => "invalid_mappings",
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
