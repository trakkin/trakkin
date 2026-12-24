use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use prost::Message;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use tonic::{Request, Response, Status};

use super::{
    ControlResult, Failure, MAXIMUM_CONCURRENT_IMAGE_READS, ProviderControl, async_trait,
    codec::*,
    model::{
        CancelAuthenticationRequest, ConnectionConfiguration, ContinueAuthenticationRequest,
        Credentials, FailureKind, Secrets, StartAuthenticationRequest,
    },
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
    image_reads: Semaphore,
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
            image_reads: Semaphore::new(MAXIMUM_CONCURRENT_IMAGE_READS),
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

    async fn list_authentication_methods(
        &self,
        _: Request<wire::ListAuthenticationMethodsRequest>,
    ) -> Result<Response<wire::ListAuthenticationMethodsResponse>, Status> {
        respond(
            self.provider.list_authentication_methods().await,
            |methods| {
                Ok(wire::ListAuthenticationMethodsResult {
                    methods: checked(encode_many(methods), |methods| {
                        validation::authentication_methods(methods)
                    })?,
                })
            },
        )
    }

    async fn start_authentication(
        &self,
        envelope: Request<wire::StartAuthenticationRequest>,
    ) -> Result<Response<wire::StartAuthenticationResponse>, Status> {
        let request =
            checked(request(envelope)?, start_authentication_request).map_err(request_error)?;
        let request = StartAuthenticationRequest {
            method: request.method,
            values: decode_many(request.values).map_err(request_error)?,
            credentials: self.credentials(request.revision, request.secrets)?,
        };
        respond(
            self.provider.start_authentication(request).await,
            |progress| encode_authentication(progress, None),
        )
    }

    async fn continue_authentication(
        &self,
        envelope: Request<wire::ContinueAuthenticationRequest>,
    ) -> Result<Response<wire::ContinueAuthenticationResponse>, Status> {
        let request =
            checked(request(envelope)?, continue_authentication_request).map_err(request_error)?;
        let request = ContinueAuthenticationRequest {
            authentication_id: request.authentication_id,
            values: decode_many(request.values).map_err(request_error)?,
            credentials: self.credentials(request.revision, request.secrets)?,
        };
        let authentication_id = request.authentication_id.clone();
        respond(
            self.provider.continue_authentication(request).await,
            |progress| encode_authentication(progress, Some(&authentication_id)),
        )
    }

    async fn cancel_authentication(
        &self,
        envelope: Request<wire::CancelAuthenticationRequest>,
    ) -> Result<Response<wire::CancelAuthenticationResponse>, Status> {
        let request = request(envelope)?;
        validation::non_empty_text(&request.authentication_id, "authentication ID")
            .map_err(request_error)?;
        respond(
            self.provider
                .cancel_authentication(CancelAuthenticationRequest {
                    authentication_id: request.authentication_id,
                    credentials: self.credentials(request.revision, request.secrets)?,
                })
                .await,
            Ok,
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

    async fn read_image(
        &self,
        envelope: Request<wire::ReadImageRequest>,
    ) -> Result<Response<wire::ReadImageResponse>, Status> {
        let request = decode_image_request(request(envelope)?).map_err(request_error)?;
        let maximum_bytes = request.maximum_bytes;
        let result = self
            .shutdown
            .run_until_cancelled(async {
                let _permit = self
                    .image_reads
                    .acquire()
                    .await
                    .expect("image semaphore is never closed");
                self.provider.read_image(request).await
            })
            .await
            .ok_or_else(|| Status::cancelled("provider is shutting down"))?;
        // Providers pass on what their service returns, so a bad image isn't a protocol violation.
        let result = result.map(Wire::into_wire).and_then(|image| {
            validation::image(&image, maximum_bytes)
                .map_err(|error| Failure::new(FailureKind::InvalidData, error.to_string()))?;
            Ok(image)
        });
        respond(result, Ok)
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
