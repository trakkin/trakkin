use trakkin_provider_sdk::control::{ClientError, model::Key};

use super::{AdapterProcessError, process::ProviderProcess};
use crate::adapters::contract::{
    AdapterConfiguration, AdapterConnectionDescription, AdapterConnectionValidation,
    AdapterOperationResult, AdapterSession, DiscoveredAdapterSources, OpenedAdapterConnection,
};

pub struct AdapterProcess {
    process: ProviderProcess,
    account_keys: Vec<Key>,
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

    pub(super) fn new(process: ProviderProcess) -> Self {
        Self {
            process,
            account_keys: Vec::new(),
        }
    }
}

impl AdapterSession for AdapterProcess {
    type Error = AdapterProcessError;

    fn describe_connection(
        &self,
    ) -> futures_util::future::BoxFuture<
        'static,
        Result<AdapterOperationResult<AdapterConnectionDescription>, Self::Error>,
    > {
        let mut client = self.process.control_client();
        Box::pin(async move { outcome("DescribeConnection", client.describe_connection().await) })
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

    async fn retire(self) -> Result<(), Self::Error> {
        self.process.retire().await
    }
}
