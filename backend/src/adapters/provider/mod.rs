mod diagnostics;
mod error;
pub mod library;
mod process;
mod sandbox;
mod session;
mod transport;

pub use error::AdapterProcessError;
pub use session::{AdapterAssetReader, AdapterProcess, ProviderLibraryClient};

use trakkin_provider_sdk::control::model::Health;

use crate::{
    adapters::contract::{
        AdapterConfiguration, AdapterLauncher, AdapterRetirement, AdapterSession, LaunchAdapter,
    },
    models::providers::{ProviderLaunchResolver, ProviderLaunchTarget},
};
use process::{ProviderProcess, validate_process_instance_id};

#[derive(Clone)]
pub struct AdapterProcessLauncher<R> {
    resolver: R,
}

impl<R> AdapterProcessLauncher<R>
where
    R: ProviderLaunchResolver,
{
    pub fn new(resolver: R) -> Self {
        Self { resolver }
    }

    async fn launch_process(
        &self,
        command: LaunchAdapter,
    ) -> Result<AdapterProcess, AdapterProcessError> {
        validate_process_instance_id(&command.process_instance_id)?;
        let target = self.resolver.resolve_provider(&command.provider_id).await?;
        self.launch_target(target, command.process_instance_id)
            .await
    }

    pub(crate) async fn launch_target(
        &self,
        target: ProviderLaunchTarget,
        process_instance_id: String,
    ) -> Result<AdapterProcess, AdapterProcessError> {
        let process = ProviderProcess::launch(target, process_instance_id).await?;
        Ok(AdapterProcess::new(process))
    }

    pub(crate) async fn probe_target(
        &self,
        target: ProviderLaunchTarget,
        process_instance_id: String,
    ) -> Result<(), AdapterProcessError> {
        let mut process = self.launch_target(target, process_instance_id).await?;
        let health = process.health().await;
        if process.retire().await? != AdapterRetirement::Graceful {
            return Err(AdapterProcessError::ProbeShutdown);
        }
        let health = health?;
        if health != Health::Ready {
            return Err(AdapterProcessError::InvalidResponse(
                "staged provider is not ready",
            ));
        }
        Ok(())
    }

    pub(crate) async fn probe_connection_target<F: Future<Output = bool> + Send>(
        &self,
        target: ProviderLaunchTarget,
        process_instance_id: String,
        configuration: AdapterConfiguration,
        expected_accounts: std::collections::BTreeSet<(String, String)>,
        bind: impl FnOnce(trakkin_provider_sdk::control::Session) + Send,
        authorized: impl Fn() -> F + Send,
    ) -> Result<(), AdapterProcessError> {
        let mut process = self.launch_target(target, process_instance_id).await?;
        let result = async {
            let health = process.health().await?;
            if health != Health::Ready {
                return Err(AdapterProcessError::InvalidResponse(
                    "candidate provider is not ready",
                ));
            }
            if !authorized().await {
                return Err(AdapterProcessError::InvalidResponse(
                    "candidate authorization changed before validation",
                ));
            }
            bind(process.take_session());
            let validated = process
                .validate_connection(configuration.clone())
                .await?
                .map_err(|_| {
                    AdapterProcessError::InvalidResponse("candidate rejected existing connection")
                })?;
            if !validated.is_empty() {
                return Err(AdapterProcessError::InvalidResponse(
                    "candidate configuration is incompatible",
                ));
            }
            if !authorized().await {
                return Err(AdapterProcessError::InvalidResponse(
                    "candidate authorization changed before opening connection",
                ));
            }
            let opened = process.open_connection(configuration).await?.map_err(|_| {
                AdapterProcessError::InvalidResponse("candidate cannot open existing connection")
            })?;
            let observed = opened
                .accounts
                .into_iter()
                .map(|account| account.key)
                .map(|key| (key.namespace, key.value))
                .collect::<std::collections::BTreeSet<_>>();
            if observed != expected_accounts {
                return Err(AdapterProcessError::InvalidResponse(
                    "candidate changes account",
                ));
            }
            let discovered = process.discover_sources().await?.map_err(|_| {
                AdapterProcessError::InvalidResponse("candidate cannot discover existing sources")
            })?;
            for source in &discovered.sources {
                process
                    .library_client()
                    .describe(source.key.clone(), crate::random_uuid()?.to_string())
                    .await
                    .map_err(|_| {
                        AdapterProcessError::InvalidResponse("candidate library profile")
                    })?;
            }
            Ok(())
        }
        .await;
        let retirement = process.retire().await?;
        result?;
        if retirement != AdapterRetirement::Graceful {
            return Err(AdapterProcessError::ProbeShutdown);
        }
        Ok(())
    }
}

impl<R> AdapterLauncher for AdapterProcessLauncher<R>
where
    R: ProviderLaunchResolver,
{
    type Session = AdapterProcess;
    type Error = AdapterProcessError;

    async fn launch(&self, command: LaunchAdapter) -> Result<Self::Session, Self::Error> {
        self.launch_process(command).await
    }
}
