use std::{io, time::Duration};

use trakkin_provider_sdk::{ClientError, Failure, FailureKind};

use crate::{
    mappings::MappingError,
    storage::{
        catalog::CatalogError, connections::ConnectionPersistenceError, database::DatabaseError,
        mappings::MappingStoreError, policies::PolicyStoreError, sync::SyncStoreError,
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
    Policy(#[from] PolicyStoreError),
    #[error(transparent)]
    Sync(#[from] SyncStoreError),
    #[error(transparent)]
    Database(#[from] DatabaseError),
    #[error(transparent)]
    MappingSource(#[from] MappingStoreError),
    #[error(transparent)]
    Mappings(#[from] MappingError),
    #[error("provider `{0}` is not installed")]
    ProviderNotFound(String),
    #[error("the provider did not start: {0}")]
    ProviderStart(#[from] io::Error),
    #[error("{0}")]
    InvalidProviderData(&'static str),
    #[error(transparent)]
    Provider(#[from] ClientError),
    #[error("nothing confirms the write: {0}")]
    UncertainWrite(Failure),
}

impl Error {
    pub fn is_temporary(&self) -> bool {
        match self {
            Self::ProviderStart(_)
            | Self::Provider(ClientError::Transport(_))
            | Self::UncertainWrite(_) => true,
            Self::Provider(ClientError::Provider(failure)) => matches!(
                failure.kind,
                FailureKind::RateLimited | FailureKind::Unavailable
            ),
            _ => false,
        }
    }

    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::Provider(ClientError::Provider(failure)) | Self::UncertainWrite(failure) => {
                failure.retry.delay()
            }
            _ => None,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest(_) => "invalid_request",
            Self::Connection(ConnectionPersistenceError::ConnectionNotFound) => {
                "connection_not_found"
            }
            Self::Catalog(CatalogError::SourceNotFound) => "source_not_found",
            Self::Catalog(CatalogError::ItemNotFound) => "item_not_found",
            Self::Catalog(CatalogError::NotScanned(_)) => "source_not_scanned",
            Self::Catalog(CatalogError::Invalid(_)) => "invalid_request",
            Self::Policy(PolicyStoreError::PolicyNotFound) => "policy_not_found",
            Self::Sync(SyncStoreError::RunNotFound) => "run_not_found",
            Self::Sync(SyncStoreError::RunInProgress) => "run_in_progress",
            Self::Sync(SyncStoreError::WriteNotFound) => "write_not_found",
            Self::Sync(SyncStoreError::NotAwaitingReview) => "run_not_awaiting_review",
            Self::MappingSource(MappingStoreError::SourceNotFound) => "mapping_source_not_found",
            Self::MappingSource(MappingStoreError::SourceExists) => "mapping_source_exists",
            Self::Connection(_)
            | Self::Catalog(CatalogError::Database(_))
            | Self::MappingSource(MappingStoreError::Database(_))
            | Self::Policy(PolicyStoreError::Database(_))
            | Self::Sync(SyncStoreError::Database(_))
            | Self::Database(_) => "internal",
            Self::Mappings(_) => "invalid_mappings",
            Self::ProviderNotFound(_) => "provider_not_found",
            Self::ProviderStart(_) => "provider_unavailable",
            Self::InvalidProviderData(_) => "invalid_provider_data",
            Self::Provider(ClientError::Transport(_)) => "provider_unavailable",
            Self::Provider(ClientError::Provider(failure)) | Self::UncertainWrite(failure) => {
                match failure.kind {
                    FailureKind::InvalidInput => "provider_rejected_input",
                    FailureKind::Authentication => "provider_authentication_failed",
                    FailureKind::Permission => "provider_permission_denied",
                    FailureKind::RateLimited => "provider_rate_limited",
                    FailureKind::Unavailable => "provider_unavailable",
                    FailureKind::Unsupported => "provider_unsupported",
                    FailureKind::Conflict => "provider_conflict",
                    FailureKind::InvalidData => "invalid_provider_data",
                    FailureKind::Internal | FailureKind::Unspecified => "provider_error",
                }
            }
        }
    }
}
