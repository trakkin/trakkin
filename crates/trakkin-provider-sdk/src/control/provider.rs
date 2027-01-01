use std::time::Duration;

use super::{
    AuthenticationMethod, AuthenticationProgress, CancelAuthenticationRequest, ConfigurationField,
    ConnectionConfiguration, ContinueAuthenticationRequest, DiscoverLibrariesResult, Failure,
    FieldProblem, Health, Image, OpenConnectionResult, ReadImageRequest, Result,
    StartAuthenticationRequest,
};

/// What Trakkin asks of a provider to set up a connection and find its libraries.
#[tonic::async_trait]
pub trait ControlProvider: Send + Sync + 'static {
    const PROVIDER_ID: &'static str;
    const PROVIDER_VERSION: &'static str;

    async fn health(&self) -> Health {
        Health::Ready
    }

    async fn describe_connection(&self) -> Result<Vec<ConfigurationField>> {
        Ok(Vec::new())
    }

    async fn validate_connection(
        &self,
        configuration: ConnectionConfiguration,
    ) -> Result<Vec<FieldProblem>>;

    async fn list_authentication_methods(&self) -> Result<Vec<AuthenticationMethod>> {
        Ok(Vec::new())
    }

    async fn start_authentication(
        &self,
        _request: StartAuthenticationRequest,
    ) -> Result<AuthenticationProgress> {
        Err(Failure::unsupported())
    }

    async fn continue_authentication(
        &self,
        _request: ContinueAuthenticationRequest,
    ) -> Result<AuthenticationProgress> {
        Err(Failure::unsupported())
    }

    async fn cancel_authentication(&self, _request: CancelAuthenticationRequest) -> Result<()> {
        Err(Failure::unsupported())
    }

    async fn open_connection(
        &self,
        configuration: ConnectionConfiguration,
    ) -> Result<OpenConnectionResult>;

    async fn discover_libraries(&self) -> Result<DiscoverLibrariesResult>;

    async fn read_image(&self, _request: ReadImageRequest) -> Result<Image> {
        Err(Failure::unsupported())
    }

    async fn shutdown(&self, _grace_period: Option<Duration>) {}
}
