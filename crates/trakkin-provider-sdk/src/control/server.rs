use std::sync::Arc;

use prost::Message;
use tonic::{Request, Response, Status};

use super::{
    ControlResult, ProviderControl, async_trait, codec::*, model::ConnectionConfiguration,
    validation, validation::ValidationError, wire,
};
use crate::codec::Wire;
use wire::control_service_server::ControlService;

pub struct Service<T> {
    provider: Arc<T>,
}

impl<T> Service<T> {
    pub fn new(provider: Arc<T>) -> Self {
        Self { provider }
    }
}

fn request<T: Message>(request: Request<T>) -> Result<T, Status> {
    check_message_size(request.get_ref(), MAXIMUM_MESSAGE_BYTES)
        .map_err(|_| Status::resource_exhausted("control request exceeds its byte budget"))?;
    Ok(request.into_inner())
}

fn configuration(
    settings: Vec<wire::ConfigurationValue>,
    secrets: Vec<wire::SecretValue>,
) -> Result<ConnectionConfiguration, Status> {
    validation::configuration_values(&settings).map_err(request_error)?;
    validation::secrets(&secrets).map_err(request_error)?;
    Ok(ConnectionConfiguration {
        settings: decode_many(settings).map_err(request_error)?,
        secrets: decode_many(secrets).map_err(request_error)?,
    })
}

fn request_error(error: ValidationError) -> Status {
    Status::invalid_argument(error.to_string())
}

fn response_error(error: ValidationError) -> Status {
    Status::data_loss(error.to_string())
}

fn respond<R: Outcome, T>(
    value: ControlResult<T>,
    encode: impl FnOnce(T) -> Result<R::Payload, ValidationError>,
) -> Result<Response<R>, Status> {
    encode_outcome(value, encode)
        .map(Response::new)
        .map_err(response_error)
}

#[async_trait]
impl<T: ProviderControl> ControlService for Service<T> {
    async fn describe_connection(
        &self,
        _: Request<wire::DescribeConnectionRequest>,
    ) -> Result<Response<wire::DescribeConnectionResponse>, Status> {
        respond(self.provider.describe_connection().await, |fields| {
            Ok(wire::DescribeConnectionResult {
                fields: checked(encode_many(fields), |fields| {
                    validation::configuration_fields(fields)
                })?,
            })
        })
    }

    async fn validate_connection(
        &self,
        envelope: Request<wire::ValidateConnectionRequest>,
    ) -> Result<Response<wire::ValidateConnectionResponse>, Status> {
        let request = request(envelope)?;
        let configuration = configuration(request.settings, request.secrets)?;
        respond(
            self.provider.validate_connection(configuration).await,
            |field_problems| {
                let field_problems = encode_many(field_problems);
                validation::field_problems(&field_problems)?;
                Ok(wire::ValidateConnectionResult { field_problems })
            },
        )
    }

    async fn open_connection(
        &self,
        envelope: Request<wire::OpenConnectionRequest>,
    ) -> Result<Response<wire::OpenConnectionResponse>, Status> {
        let request = request(envelope)?;
        let configuration = configuration(request.settings, request.secrets)?;
        respond(
            self.provider.open_connection(configuration).await,
            |value| checked(value.into_wire(), validation::open_connection_result),
        )
    }

    async fn discover_sources(
        &self,
        _: Request<wire::DiscoverSourcesRequest>,
    ) -> Result<Response<wire::DiscoverSourcesResponse>, Status> {
        respond(self.provider.discover_sources().await, |value| {
            checked(value.into_wire(), validation::discover_sources_result)
        })
    }
}
