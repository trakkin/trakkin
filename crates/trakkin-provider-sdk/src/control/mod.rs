mod client;

use std::sync::Arc;

use tonic::{Request, Response, Status};

pub use crate::wire::trakkin::control::v1::{
    ConfigurationField, ConfigurationValue, Source, control_service_server::ControlServiceServer,
};
use crate::{
    common::Failure,
    wire::{
        respond,
        trakkin::control::v1::{
            ConnectionDescription, DescribeConnectionRequest, DescribeConnectionResponse,
            DiscoverSourcesRequest, DiscoverSourcesResponse, OpenConnectionRequest,
            OpenConnectionResponse, Sources, control_service_server::ControlService,
            describe_connection_response, discover_sources_response, open_connection_response,
        },
    },
};
pub use client::Client;

#[tonic::async_trait]
pub trait ProviderControl: Send + Sync + 'static {
    async fn describe_connection(&self) -> Result<Vec<ConfigurationField>, Failure>;

    async fn open_connection(&self, settings: Vec<ConfigurationValue>) -> Result<(), Failure>;

    async fn discover_sources(&self) -> Result<Vec<Source>, Failure>;
}

pub(crate) struct Service<T>(pub(crate) Arc<T>);

#[tonic::async_trait]
impl<T: ProviderControl> ControlService for Service<T> {
    async fn describe_connection(
        &self,
        _: Request<DescribeConnectionRequest>,
    ) -> Result<Response<DescribeConnectionResponse>, Status> {
        let description = self.0.describe_connection().await;
        let description = description.map(|fields| ConnectionDescription { fields });
        respond!(
            DescribeConnectionResponse,
            describe_connection_response,
            description
        )
    }

    async fn open_connection(
        &self,
        request: Request<OpenConnectionRequest>,
    ) -> Result<Response<OpenConnectionResponse>, Status> {
        let opened = self.0.open_connection(request.into_inner().settings).await;
        respond!(OpenConnectionResponse, open_connection_response, opened)
    }

    async fn discover_sources(
        &self,
        _: Request<DiscoverSourcesRequest>,
    ) -> Result<Response<DiscoverSourcesResponse>, Status> {
        let sources = self.0.discover_sources().await;
        let sources = sources.map(|sources| Sources { sources });
        respond!(DiscoverSourcesResponse, discover_sources_response, sources)
    }
}
