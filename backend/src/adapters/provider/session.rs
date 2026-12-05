use trakkin_provider_sdk::control::{
    ClientError,
    model::{AssetOwner, Health, Key, ReadAssetRequest},
};

use super::{
    AdapterProcessError,
    process::{ProviderAssetClient, ProviderProcess},
};
use crate::adapters::contract::{
    AdapterAssetOwner, AdapterAuthenticationStep, AdapterBinaryAsset, AdapterConfiguration,
    AdapterConnectionSchema, AdapterConnectionValidation, AdapterIdentity, AdapterOperationResult,
    AdapterRetirement, AdapterSession, CancelAdapterAuthentication, ContinueAdapterAuthentication,
    DiscoveredAdapterSources, OpenedAdapterConnection, ReadAdapterAsset,
    StartAdapterAuthentication,
};

pub struct AdapterProcess {
    process: ProviderProcess,
    account_keys: Vec<Key>,
}

#[derive(Clone)]
pub struct AdapterAssetReader {
    process: ProviderAssetClient,
}

pub type ProviderLibraryClient =
    trakkin_provider_sdk::library::Client<super::transport::ProviderChannel>;

fn outcome<T>(
    operation: &'static str,
    result: Result<T, ClientError>,
) -> Result<AdapterOperationResult<T>, AdapterProcessError> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(ClientError::Provider(error)) => Ok(Err(error)),
        Err(error) => Err(AdapterProcessError::control(operation, error)),
    }
}

impl AdapterProcess {
    pub fn library_client(&self) -> ProviderLibraryClient {
        self.process.library_client()
    }

    pub fn asset_reader(&self) -> AdapterAssetReader {
        AdapterAssetReader {
            process: self.process.asset_client(),
        }
    }

    pub(super) fn new(process: ProviderProcess) -> Self {
        Self {
            process,
            account_keys: Vec::new(),
        }
    }
}

impl AdapterSession for AdapterProcess {
    type Error = AdapterProcessError;

    fn take_session(&mut self) -> trakkin_provider_sdk::control::Session {
        self.process.take_session()
    }

    fn identity(&self) -> &AdapterIdentity {
        self.process.identity()
    }

    fn installation_id(&self) -> Option<uuid::Uuid> {
        Some(self.process.artifact_id())
    }

    async fn health(&mut self) -> Result<Health, Self::Error> {
        self.process
            .client()
            .health()
            .await
            .map_err(|error| AdapterProcessError::control("Health", error))
    }

    fn connection_schema(
        &self,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<AdapterOperationResult<AdapterConnectionSchema>, Self::Error>,
    > {
        let mut client = self.process.control_client();
        Box::pin(async move {
            let description =
                match outcome("DescribeConnection", client.describe_connection().await)? {
                    Ok(description) => description,
                    Err(error) => return Ok(Err(error)),
                };
            let authentication_methods = match outcome(
                "ListAuthenticationMethods",
                client.list_authentication_methods().await,
            )? {
                Ok(methods) => methods,
                Err(error) => return Ok(Err(error)),
            };
            Ok(Ok(AdapterConnectionSchema {
                description,
                authentication_methods,
            }))
        })
    }

    async fn validate_connection(
        &mut self,
        configuration: AdapterConfiguration,
    ) -> Result<AdapterOperationResult<AdapterConnectionValidation>, Self::Error> {
        outcome(
            "ValidateConnection",
            self.process
                .client()
                .validate_connection(configuration)
                .await,
        )
    }

    async fn start_authentication(
        &mut self,
        command: StartAdapterAuthentication,
    ) -> Result<AdapterOperationResult<AdapterAuthenticationStep>, Self::Error> {
        outcome(
            "StartAuthentication",
            self.process.client().start_authentication(command).await,
        )
    }

    async fn continue_authentication(
        &mut self,
        command: ContinueAdapterAuthentication,
    ) -> Result<AdapterOperationResult<AdapterAuthenticationStep>, Self::Error> {
        outcome(
            "ContinueAuthentication",
            self.process.client().continue_authentication(command).await,
        )
    }

    async fn cancel_authentication(
        &mut self,
        command: CancelAdapterAuthentication,
    ) -> Result<AdapterOperationResult<()>, Self::Error> {
        outcome(
            "CancelAuthentication",
            self.process.client().cancel_authentication(command).await,
        )
    }

    async fn open_connection(
        &mut self,
        configuration: AdapterConfiguration,
    ) -> Result<AdapterOperationResult<OpenedAdapterConnection>, Self::Error> {
        let result = outcome(
            "OpenConnection",
            self.process.client().open_connection(configuration).await,
        )?;
        if let Ok(value) = &result {
            self.account_keys = value
                .accounts
                .iter()
                .map(|account| account.key.clone())
                .collect();
        }
        Ok(result)
    }

    async fn discover_sources(
        &mut self,
    ) -> Result<AdapterOperationResult<DiscoveredAdapterSources>, Self::Error> {
        if self.account_keys.is_empty() {
            return Err(AdapterProcessError::ConnectionNotOpen);
        }
        outcome(
            "DiscoverSources",
            self.process
                .client()
                .discover_sources(&self.account_keys)
                .await,
        )
    }

    async fn read_asset(
        &mut self,
        command: ReadAdapterAsset,
    ) -> Result<AdapterOperationResult<AdapterBinaryAsset>, Self::Error> {
        self.asset_reader().read(command).await
    }

    async fn retire(self) -> Result<AdapterRetirement, Self::Error> {
        self.process.retire().await
    }
}

impl AdapterAssetReader {
    pub(crate) async fn reserve(
        &self,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, AdapterProcessError> {
        self.process
            .reserve()
            .await
            .map_err(|error| AdapterProcessError::control("ReadAsset", error))
    }

    pub async fn read(
        &mut self,
        command: ReadAdapterAsset,
    ) -> Result<AdapterOperationResult<AdapterBinaryAsset>, AdapterProcessError> {
        let permit = self.reserve().await?;
        self.read_reserved(&permit, command).await
    }

    pub(crate) async fn read_reserved(
        &mut self,
        permit: &tokio::sync::OwnedSemaphorePermit,
        command: ReadAdapterAsset,
    ) -> Result<AdapterOperationResult<AdapterBinaryAsset>, AdapterProcessError> {
        let owner = match command.owner {
            AdapterAssetOwner::Connection => AssetOwner::Connection,
            AdapterAssetOwner::Source(source) => AssetOwner::Source(source),
            AdapterAssetOwner::Item { source, item } => AssetOwner::Item {
                source,
                entity: item,
            },
        };
        let request = ReadAssetRequest {
            owner,
            asset_key: command.asset_key,
            maximum_bytes: command.maximum_bytes,
        };
        Ok(outcome(
            "ReadAsset",
            self.process
                .read_reserved(permit, request, &command.allowed_content_types)
                .await,
        )?
        .map(|result| AdapterBinaryAsset {
            full_length: result.content.len() as u64,
            sha256_digest: result.sha256_digest().to_vec(),
            content: result.content,
            content_type: result.content_type,
            cache_control: result.cache_control,
        }))
    }
}
