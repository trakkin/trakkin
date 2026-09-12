use std::{io, process::ExitCode};

use tracing::{error, info};

use super::serve_provider;
use crate::{
    bootstrap::read_launch_request,
    control::{ControlResult, ProviderControl},
    library::LibraryProvider,
};

pub async fn run_provider<T>(create: impl FnOnce(&str) -> ControlResult<T>) -> ExitCode
where
    T: ProviderControl + LibraryProvider,
{
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(io::stderr)
        .init();

    let result = async {
        let launch = read_launch_request(io::stdin().lock()).map_err(|_| "bootstrap")?;
        let provider = create(&launch.process_instance_id).map_err(|_| "client")?;
        info!("Provider started");
        serve_provider(&launch, provider, io::stdout())
            .await
            .map_err(|_| "serve")
    }
    .await;

    match result {
        Ok(()) => {
            info!("Provider stopped");
            ExitCode::SUCCESS
        }
        Err(stage) => {
            error!(stage, "Provider stopped with an error");
            ExitCode::FAILURE
        }
    }
}
