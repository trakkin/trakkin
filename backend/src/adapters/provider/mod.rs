mod child;
mod diagnostics;
mod error;
pub mod library;
mod process;
mod sandbox;
mod transport;

pub use child::{ProcessIdentity, Retirement};
pub use error::ProviderProcessError;
pub use process::{Answer, ConnectionSchema, ImageReader, ProviderLibraryClient, ProviderProcess};

use std::collections::BTreeSet;

use trakkin_provider_sdk::control::{ConnectionConfiguration, Health, Secrets, Session};

use crate::models::providers::{ProviderLaunchResolver, ProviderLaunchTarget};
use child::{ProviderChild, validate_process_instance_id};

#[derive(Clone)]
pub struct ProviderLauncher<R> {
    resolver: R,
}

impl<R: ProviderLaunchResolver> ProviderLauncher<R> {
    pub fn new(resolver: R) -> Self {
        Self { resolver }
    }

    pub async fn launch(
        &self,
        provider_id: &str,
        process_instance_id: String,
    ) -> Result<ProviderProcess, ProviderProcessError> {
        validate_process_instance_id(&process_instance_id)?;
        let target = self.resolver.resolve_provider(provider_id).await?;
        launch_target(target, process_instance_id).await
    }
}

/// Checks that a provider starts, reports itself ready and stops on request.
pub(crate) async fn probe(
    target: ProviderLaunchTarget,
    process_instance_id: String,
) -> Result<(), ProviderProcessError> {
    let mut process = launch_target(target, process_instance_id).await?;
    let ready = require_ready(&mut process, "staged provider is not ready").await;
    if process.retire().await? != Retirement::Graceful {
        return Err(ProviderProcessError::ProbeShutdown);
    }
    ready
}

/// Checks that a provider can take over a connection with the same accounts and libraries.
pub(crate) async fn probe_connection<F: Future<Output = bool> + Send>(
    target: ProviderLaunchTarget,
    process_instance_id: String,
    configuration: ConnectionConfiguration<Secrets>,
    expected_accounts: BTreeSet<(String, String)>,
    bind: impl FnOnce(Session) + Send,
    authorized: impl Fn() -> F + Send,
) -> Result<(), ProviderProcessError> {
    let mut process = launch_target(target, process_instance_id).await?;
    let result: Result<(), ProviderProcessError> = async {
        require_ready(&mut process, "candidate provider is not ready").await?;
        require(
            authorized().await,
            "candidate authorization changed before validation",
        )?;
        bind(process.take_session());
        let problems = process
            .validate_connection(configuration.clone())
            .await?
            .map_err(|_| refused("candidate rejected existing connection"))?;
        require(
            problems.is_empty(),
            "candidate configuration is incompatible",
        )?;
        require(
            authorized().await,
            "candidate authorization changed before opening connection",
        )?;
        let opened = process
            .open_connection(configuration)
            .await?
            .map_err(|_| refused("candidate cannot open existing connection"))?;
        let accounts = opened
            .accounts
            .into_iter()
            .map(|account| (account.key.namespace, account.key.value))
            .collect::<BTreeSet<_>>();
        require(accounts == expected_accounts, "candidate changes account")?;
        let discovered = process
            .discover_libraries()
            .await?
            .map_err(|_| refused("candidate cannot discover existing libraries"))?;
        for library in discovered.libraries {
            let request_id = crate::random_uuid()?.to_string();
            process
                .library_client()
                .describe(library.key, request_id)
                .await
                .map_err(|_| refused("candidate library profile"))?;
        }
        Ok(())
    }
    .await;
    let retirement = process.retire().await?;
    result?;
    if retirement != Retirement::Graceful {
        return Err(ProviderProcessError::ProbeShutdown);
    }
    Ok(())
}

async fn launch_target(
    target: ProviderLaunchTarget,
    process_instance_id: String,
) -> Result<ProviderProcess, ProviderProcessError> {
    let child = ProviderChild::launch(target, process_instance_id).await?;
    Ok(ProviderProcess::new(child))
}

async fn require_ready(
    process: &mut ProviderProcess,
    reason: &'static str,
) -> Result<(), ProviderProcessError> {
    require(process.health().await? == Health::Ready, reason)
}

fn require(condition: bool, reason: &'static str) -> Result<(), ProviderProcessError> {
    if condition {
        Ok(())
    } else {
        Err(refused(reason))
    }
}

fn refused(reason: &'static str) -> ProviderProcessError {
    ProviderProcessError::InvalidResponse(reason)
}
