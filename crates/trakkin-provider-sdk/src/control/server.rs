use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use prost::Message;
use tokio_util::sync::CancellationToken;
use tonic::{Request, Response, Status};

use super::{
    ControlResult, ProviderControl, async_trait,
    codec::*,
    model::{ConnectionConfiguration, Credentials, Secrets},
    validation,
    validation::ValidationError,
    wire,
};
use crate::{PROTOCOL_VERSION, codec::Wire};
use wire::control_service_server::ControlService;

pub struct Service<T> {
    provider: Arc<T>,
    handshaken: AtomicBool,
    credentials: OnceLock<Credentials>,
    process_instance_id: String,
    shutdown: CancellationToken,
}

impl<T> Service<T> {
    fn configuration(
        &self,
        settings: Vec<wire::ConfigurationValue>,
        revision: i64,
        secrets: Vec<wire::SecretValue>,
    ) -> Result<ConnectionConfiguration, Status> {
        validation::configuration_values(&settings).map_err(request_error)?;
        Ok(ConnectionConfiguration {
            settings: decode_many(settings).map_err(request_error)?,
            credentials: self.credentials(revision, secrets)?,
        })
    }

    fn credentials(
        &self,
        revision: i64,
        secrets: Vec<wire::SecretValue>,
    ) -> Result<Credentials, Status> {
        let handle = self
            .credentials
            .get()
            .ok_or_else(|| Status::failed_precondition("session required"))?;
        handle.install(Secrets::decode(revision, secrets).map_err(request_error)?);
        Ok(handle.clone())
    }

    pub fn new(provider: Arc<T>, process_instance_id: impl Into<String>) -> Self {
        Self::with_shutdown(provider, process_instance_id, CancellationToken::new())
    }

    pub(crate) fn with_shutdown(
        provider: Arc<T>,
        process_instance_id: impl Into<String>,
        shutdown: CancellationToken,
    ) -> Self {
        Self {
            provider,
            handshaken: AtomicBool::new(false),
            credentials: OnceLock::new(),
            process_instance_id: process_instance_id.into(),
            shutdown,
        }
    }
}

fn request<T: Message>(request: Request<T>) -> Result<T, Status> {
    check_message_size(request.get_ref(), MAXIMUM_MESSAGE_BYTES)
        .map_err(|_| Status::resource_exhausted("control request exceeds its byte budget"))?;
    Ok(request.into_inner())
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
    async fn handshake(
        &self,
        envelope: Request<wire::HandshakeRequest>,
    ) -> Result<Response<wire::HandshakeResponse>, Status> {
        let request = request(envelope)?;
        if request.process_instance_id != self.process_instance_id {
            return Err(Status::failed_precondition("bootstrap instance mismatch"));
        }
        validation::protocol_version(&request.protocol_version)
            .map_err(|error| Status::failed_precondition(error.to_string()))?;
        validation::non_empty_text(T::PROVIDER_ID, "provider ID").map_err(response_error)?;
        validation::non_empty_text(T::PROVIDER_VERSION, "provider version")
            .map_err(response_error)?;
        self.handshaken.store(true, Ordering::Relaxed);
        Ok(Response::new(wire::HandshakeResponse {
            provider_id: T::PROVIDER_ID.into(),
            provider_version: T::PROVIDER_VERSION.into(),
            process_instance_id: self.process_instance_id.clone(),
            protocol_version: PROTOCOL_VERSION.to_string(),
        }))
    }

    type SessionStream =
        tokio_stream::wrappers::ReceiverStream<Result<wire::ProviderMessage, Status>>;

    async fn session(
        &self,
        request: Request<tonic::Streaming<wire::HostMessage>>,
    ) -> Result<Response<Self::SessionStream>, Status> {
        if !self.handshaken.load(Ordering::Relaxed) {
            return Err(Status::failed_precondition("handshake required"));
        }
        let (handle, messages) = Credentials::connect(request.into_inner(), self.shutdown.clone());
        self.credentials
            .set(handle)
            .map_err(|_| Status::already_exists("session already open"))?;
        Ok(Response::new(messages))
    }

    async fn health(
        &self,
        _: Request<wire::HealthRequest>,
    ) -> Result<Response<wire::HealthResponse>, Status> {
        encode_health(self.provider.health().await)
            .map(Response::new)
            .map_err(response_error)
    }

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
        let configuration =
            self.configuration(request.settings, request.revision, request.secrets)?;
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
        let configuration =
            self.configuration(request.settings, request.revision, request.secrets)?;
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

    async fn shutdown(
        &self,
        envelope: Request<wire::ShutdownRequest>,
    ) -> Result<Response<wire::ShutdownResponse>, Status> {
        let request = request(envelope)?;
        let grace_period = request
            .grace_period
            .as_ref()
            .map(|period| decode_duration(period, "shutdown grace period"))
            .transpose()
            .map_err(request_error)?;
        self.shutdown.cancel();
        self.provider.shutdown(grace_period).await;
        Ok(Response::new(wire::ShutdownResponse {}))
    }
}
