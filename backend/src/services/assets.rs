use std::{future::Future, pin::Pin};

use trakkin_provider_sdk::control::MAXIMUM_ASSET_BYTES;
use uuid::Uuid;

use crate::{
    adapters::{
        contract::{
            AdapterAssetOwner, AdapterBinaryAsset, AdapterCallError, AdapterKey, ReadAdapterAsset,
        },
        provider::AdapterProcess,
        sessions::{ProcessSessionRegistry, SessionAdmissionError},
    },
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    models::catalog::{BinaryAssetKey, ProviderItemKey},
    storage::assets::{PostgresProviderAccessRepository, ProviderAccessError},
};

pub type AssetFuture<'a, T, E> = Pin<Box<dyn Future<Output = Result<T, E>> + Send + 'a>>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BinaryAssetTarget {
    pub connection_id: Uuid,
    pub provider: String,
    pub deployment: crate::models::providers::ProviderDeployment,
    pub execution_revision: i64,
    pub capability_revision: i64,
    pub account_id: Uuid,
    pub owner: AdapterAssetOwner,
    pub asset_key: AdapterKey,
    pub maximum_bytes: u64,
    pub content_types: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadItemArtwork {
    pub user_id: Uuid,
    pub source_id: Uuid,
    pub provider_item_key: ProviderItemKey,
    pub asset_key: BinaryAssetKey,
}

#[derive(Clone, Debug)]
pub struct ReadDirectoryArtwork {
    pub user_id: Uuid,
    pub source_id: Uuid,
    pub connection: bool,
    pub asset_key: BinaryAssetKey,
}

pub struct BinaryAssetService {
    repository: PostgresProviderAccessRepository,
    sessions: ProcessSessionRegistry<AdapterProcess>,
}

#[derive(Debug)]
enum BinaryAssetServiceError {
    InvalidTarget,
    Admission(SessionAdmissionError),
    Repository(ProviderAccessError),
    Rejected(AdapterCallError),
    Adapter,
}

pub trait BinaryAssetInteraction: Send + Sync {
    fn read_directory_artwork(
        &self,
        command: ReadDirectoryArtwork,
    ) -> AssetFuture<'_, AdapterBinaryAsset, ApplicationError>;

    fn read_item_artwork(
        &self,
        command: ReadItemArtwork,
    ) -> AssetFuture<'_, AdapterBinaryAsset, ApplicationError>;
}

impl BinaryAssetInteraction for BinaryAssetService {
    fn read_directory_artwork(
        &self,
        command: ReadDirectoryArtwork,
    ) -> AssetFuture<'_, AdapterBinaryAsset, ApplicationError> {
        Box::pin(async move {
            self.read_target(|| self.repository.resolve_directory_artwork(&command))
                .await
                .map_err(IntoApplicationError::into_application_error)
        })
    }

    fn read_item_artwork(
        &self,
        command: ReadItemArtwork,
    ) -> AssetFuture<'_, AdapterBinaryAsset, ApplicationError> {
        Box::pin(async move {
            self.read_target(|| self.repository.resolve_item_artwork(&command))
                .await
                .map_err(IntoApplicationError::into_application_error)
        })
    }
}

impl BinaryAssetService {
    pub fn new(
        repository: PostgresProviderAccessRepository,
        sessions: ProcessSessionRegistry<AdapterProcess>,
    ) -> Self {
        Self {
            repository,
            sessions,
        }
    }

    async fn read_target<F: Future<Output = Result<BinaryAssetTarget, ProviderAccessError>>>(
        &self,
        resolve: impl Fn() -> F,
    ) -> Result<AdapterBinaryAsset, BinaryAssetServiceError> {
        let target = resolve().await?;
        let maximum_bytes = MAXIMUM_ASSET_BYTES.min(target.maximum_bytes);
        if maximum_bytes == 0 || target.content_types.is_empty() {
            return Err(BinaryAssetServiceError::InvalidTarget);
        }
        let access = self
            .sessions
            .read(target.connection_id)
            .await
            .map_err(BinaryAssetServiceError::Admission)?;
        let (mut reader, retired) = access
            .ready(
                &target.provider,
                target.deployment,
                AdapterProcess::asset_reader,
            )
            .await
            .map_err(BinaryAssetServiceError::Admission)?;
        drop(access);
        let unavailable = || BinaryAssetServiceError::Admission(SessionAdmissionError::Unavailable);
        let permit = tokio::select! {
            biased;
            () = retired.cancelled() => return Err(unavailable()),
            permit = reader.reserve() => permit.map_err(|_| unavailable())?,
        };
        let _access = self
            .sessions
            .read(target.connection_id)
            .await
            .map_err(BinaryAssetServiceError::Admission)?;
        if retired.is_cancelled() {
            return Err(unavailable());
        }
        if resolve().await? != target {
            return Err(ProviderAccessError::PublicationExpired.into());
        }
        self.sessions
            .require_deployment(&target.provider, target.deployment)
            .await
            .map_err(BinaryAssetServiceError::Admission)?;
        let command = ReadAdapterAsset {
            owner: target.owner.clone(),
            asset_key: target.asset_key.clone(),
            maximum_bytes,
            allowed_content_types: target.content_types.clone(),
        };
        let asset = tokio::select! {
            biased;
            () = retired.cancelled() => return Err(unavailable()),
            asset = reader.read_reserved(&permit, command) => asset,
        }.map_err(|_| BinaryAssetServiceError::Adapter)?
            .map_err(|error| {
                tracing::warn!(connection.id = %target.connection_id, provider.operation = "ReadAsset", failure.category = ?error.kind, failure.retry = ?error.retry, "provider rejected asset read");
                BinaryAssetServiceError::Rejected(error)
            })?;
        self.sessions
            .require_deployment(&target.provider, target.deployment)
            .await
            .map_err(BinaryAssetServiceError::Admission)?;
        // A rescan can revoke access while the image is still in flight.
        if resolve().await? != target {
            return Err(ProviderAccessError::PublicationExpired.into());
        }
        Ok(asset)
    }
}

impl From<ProviderAccessError> for BinaryAssetServiceError {
    fn from(error: ProviderAccessError) -> Self {
        Self::Repository(error)
    }
}

impl IntoApplicationError for BinaryAssetServiceError {
    fn into_application_error(self) -> ApplicationError {
        match self {
            Self::InvalidTarget => ApplicationError::new(
                ApplicationErrorCode::InvalidProviderData,
                "binary asset capability is invalid",
            ),
            Self::Admission(error) => error.into_application_error(),
            Self::Repository(error) => error.into_application_error(),
            Self::Rejected(error) => error.into_application_error(),
            Self::Adapter => ApplicationError::internal("binary asset adapter operation failed"),
        }
    }
}
