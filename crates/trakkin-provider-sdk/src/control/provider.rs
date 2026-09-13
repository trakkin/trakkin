use super::{Failure, async_trait, model::*};

pub type ControlResult<T> = Result<T, Failure>;

#[async_trait]
pub trait ProviderControl: Send + Sync + 'static {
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
}
