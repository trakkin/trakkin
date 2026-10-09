use std::time::Duration;

use super::{Failure, async_trait, model::*};

pub type ControlResult<T> = Result<T, Failure>;

#[async_trait]
pub trait ProviderControl: Send + Sync + 'static {
    const PROVIDER_ID: &'static str;
    const PROVIDER_VERSION: &'static str;

    async fn health(&self) -> Health {
        Health::Ready
    }

    async fn describe_connection(&self) -> ControlResult<Vec<ConfigurationField>> {
        Ok(Vec::new())
    }

    async fn validate_connection(
        &self,
        configuration: ConnectionConfiguration,
    ) -> ControlResult<Vec<FieldProblem>>;

    async fn open_connection(
        &self,
        configuration: ConnectionConfiguration,
    ) -> ControlResult<OpenConnectionResult>;

    async fn discover_sources(&self) -> ControlResult<DiscoverSourcesResult>;

    async fn shutdown(&self, _grace_period: Option<Duration>) {}
}
