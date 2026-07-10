use std::sync::Arc;

use tonic::{Request, Response, Status};

mod wire {
    tonic::include_proto!("trakkin.control.v1");
}

pub use wire::{
    ConfigurationField, ConfigurationValue, DescribeConnectionRequest, DescribeConnectionResponse,
    OpenConnectionRequest, OpenConnectionResponse,
    control_service_client::ControlServiceClient,
    control_service_server::{ControlService, ControlServiceServer},
};

#[tonic::async_trait]
pub trait ProviderControl: Send + Sync + 'static {
    async fn describe_connection(&self) -> Result<Vec<ConfigurationField>, Status>;

    async fn open_connection(&self, settings: Vec<ConfigurationValue>) -> Result<(), Status>;
}

pub(crate) struct Service<T>(pub(crate) Arc<T>);

#[tonic::async_trait]
impl<T: ProviderControl> ControlService for Service<T> {
    async fn describe_connection(
        &self,
        _: Request<DescribeConnectionRequest>,
    ) -> Result<Response<DescribeConnectionResponse>, Status> {
        let fields = self.0.describe_connection().await?;
        Ok(Response::new(DescribeConnectionResponse { fields }))
    }

    async fn open_connection(
        &self,
        request: Request<OpenConnectionRequest>,
    ) -> Result<Response<OpenConnectionResponse>, Status> {
        self.0
            .open_connection(request.into_inner().settings)
            .await?;
        Ok(Response::new(OpenConnectionResponse {}))
    }
}
