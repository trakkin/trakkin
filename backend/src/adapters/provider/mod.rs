mod diagnostics;
mod error;
pub mod library;
mod process;
mod session;
mod transport;

pub use error::AdapterProcessError;
pub use session::{AdapterProcess, ProviderLibraryClient};

use crate::{
    adapters::contract::{AdapterLauncher, LaunchAdapter},
    services::providers::Providers,
};
use process::{ProviderProcess, validate_process_instance_id};

#[derive(Clone)]
pub struct AdapterProcessLauncher {
    providers: Providers,
}

impl AdapterProcessLauncher {
    pub fn new(providers: Providers) -> Self {
        Self { providers }
    }

    async fn launch_process(
        &self,
        command: LaunchAdapter,
    ) -> Result<AdapterProcess, AdapterProcessError> {
        validate_process_instance_id(&command.process_instance_id)?;
        let executable = self.providers.executable(&command.provider_id)?;
        let process = ProviderProcess::launch(command, &executable).await?;
        Ok(AdapterProcess::new(process))
    }
}

impl AdapterLauncher for AdapterProcessLauncher {
    type Session = AdapterProcess;
    type Error = AdapterProcessError;

    async fn launch(&self, command: LaunchAdapter) -> Result<Self::Session, Self::Error> {
        self.launch_process(command).await
    }
}
