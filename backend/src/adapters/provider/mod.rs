mod diagnostics;
mod error;
pub mod library;
mod process;
mod sandbox;
mod session;
mod transport;

pub use error::AdapterProcessError;
pub use session::{AdapterProcess, ProviderLibraryClient};

use trakkin_provider_sdk::control::model::Health;

use crate::{
    adapters::contract::{AdapterLauncher, AdapterRetirement, AdapterSession, LaunchAdapter},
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
