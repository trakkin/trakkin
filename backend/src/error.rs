use std::io;

use trakkin_provider_sdk::{Code, Status};

use crate::{
    mappings::MappingError,
    storage::{
        catalog::CatalogError, connections::ConnectionPersistenceError, database::DatabaseError,
    },
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    InvalidRequest(&'static str),
    #[error(transparent)]
    Connection(#[from] ConnectionPersistenceError),
    #[error(transparent)]
    Catalog(#[from] CatalogError),
    #[error(transparent)]
    Database(#[from] DatabaseError),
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
            Self::Catalog(CatalogError::SourceNotFound) => "source_not_found",
            Self::Catalog(CatalogError::NotScanned(_)) => "source_not_scanned",
            Self::Catalog(CatalogError::Invalid(_)) => "invalid_request",
            Self::Connection(_) | Self::Catalog(CatalogError::Database(_)) | Self::Database(_) => {
                "internal"
            }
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
