use std::collections::BTreeMap;

use trakkin_provider_sdk::{ClientError, ConfigurationValue, Source};

use super::{AdapterProcessError, process::ProviderProcess};
use crate::adapters::contract::{
    AdapterConnectionDescription, AdapterOperationResult, AdapterSession,
};

pub struct AdapterProcess {
    process: ProviderProcess,
}

pub type ProviderLibraryClient = trakkin_provider_sdk::library::Client;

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
        Self { process }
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

    async fn open_connection(
        &mut self,
        settings: BTreeMap<String, String>,
    ) -> Result<AdapterOperationResult<()>, Self::Error> {
        let settings = settings
            .into_iter()
            .map(|(key, value)| ConfigurationValue { key, value })
            .collect();
        outcome(
            "OpenConnection",
            self.process.client().open_connection(settings).await,
        )
    }

    async fn discover_sources(
        &mut self,
    ) -> Result<AdapterOperationResult<Vec<Source>>, Self::Error> {
        outcome(
            "DiscoverSources",
            self.process.client().discover_sources().await,
        )
    }

    async fn retire(self) -> Result<(), Self::Error> {
        self.process.retire().await
    }
}
