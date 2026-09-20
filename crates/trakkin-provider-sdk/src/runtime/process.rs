use std::{io, process::ExitCode};

use tracing::{Level, error, info};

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
        .json()
        .with_ansi(false)
        .with_max_level(Level::INFO)
        .with_writer(io::stderr)
        .init();

    let result = async {
        let launch = read_launch_request(io::stdin().lock()).map_err(|_| "bootstrap")?;
        let provider = create(&launch.process_instance_id).map_err(|_| "client")?;
        info!(event.name = "started", process_instance_id = %launch.process_instance_id, "Provider started");
        serve_provider(&launch, provider, io::stdout()).await.map_err(|_| "serve")
    }
    .await;

    match result {
        Ok(()) => {
            info!(event.name = "stopped", "Provider stopped");
            ExitCode::SUCCESS
        }
        Err(stage) => {
            error!(
                event.name = "failed",
                provider.stage = stage,
                "Provider stopped with an error"
            );
            ExitCode::FAILURE
        }
    }
}
