use std::io;

use trakkin_provider_sdk::{
    control::{self, ControlResult, ProviderControl, model},
    library::LibraryProvider,
    read_launch_request, serve_provider,
};

struct Fixture;

impl LibraryProvider for Fixture {}

#[control::async_trait]
impl ProviderControl for Fixture {
    const PROVIDER_ID: &'static str = "example.release";
    const PROVIDER_VERSION: &'static str = match option_env!("TRAKKIN_APP_TEST_RELEASE_VERSION") {
        Some(version) => version,
        None => "0.0.0",
    };

    async fn validate_connection(
        &self,
        _: model::ConnectionConfiguration,
    ) -> ControlResult<Vec<model::FieldProblem>> {
        Ok(Vec::new())
    }

    async fn open_connection(
        &self,
        _: model::ConnectionConfiguration,
    ) -> ControlResult<model::OpenConnectionResult> {
        Err(control::Failure::unsupported())
    }

    async fn discover_sources(&self) -> ControlResult<model::DiscoverSourcesResult> {
        Err(control::Failure::unsupported())
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let launch = read_launch_request(io::stdin().lock())?;
    serve_provider(&launch, Fixture, io::stdout()).await?;
    Ok(())
}
