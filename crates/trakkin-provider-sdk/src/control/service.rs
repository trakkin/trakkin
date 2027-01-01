use std::{
    future::Future,
    sync::{Arc, OnceLock},
    time::Duration,
};

use futures_util::{StreamExt, stream::BoxStream};
use tokio::{sync::Semaphore, time::Instant};
use tokio_util::sync::CancellationToken;
use tonic::{Request, Response, Status, Streaming};

use super::{
    CancelAuthenticationRequest, ConnectionConfiguration, ContinueAuthenticationRequest,
    ControlProvider, Credentials, FieldProblem, MAX_CONCURRENT_IMAGE_READS, Secrets,
    StartAuthenticationRequest,
    codec::{decode_duration, decode_image_request, encode_authentication, encode_health},
    validation,
    wire::{self, control_service_server::ControlService},
};
use crate::{
    PROTOCOL_VERSION,
    codec::{RpcResult, Wire, decode_many, encode_many, respond},
    common::{DEADLINE, ValidationError, checked, text},
};

pub struct Service<T> {
    provider: Arc<T>,
    process_instance_id: String,
    shutdown: CancellationToken,
    credentials: OnceLock<Credentials>,
    image_reads: Semaphore,
}

impl<T> Service<T> {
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
            process_instance_id: process_instance_id.into(),
            shutdown,
            credentials: OnceLock::new(),
            image_reads: Semaphore::new(MAX_CONCURRENT_IMAGE_READS),
        }
    }

    fn configuration(
        &self,
        settings: Vec<wire::ConfigurationValue>,
        revision: i64,
        secrets: Vec<wire::SecretValue>,
    ) -> Result<ConnectionConfiguration, Status> {
        validation::configuration_values(&settings).map_err(rejected)?;
        Ok(ConnectionConfiguration {
            settings: decode_many(settings).map_err(rejected)?,
            credentials: self.credentials(revision, secrets)?,
        })
    }

    fn credentials(
        &self,
        revision: i64,
        secrets: Vec<wire::SecretValue>,
    ) -> Result<Credentials, Status> {
        let credentials = self
            .credentials
            .get()
            .ok_or_else(|| Status::failed_precondition("session required"))?;
        credentials.install(Secrets::decode(revision, secrets).map_err(rejected)?);
        Ok(credentials.clone())
    }
}

#[tonic::async_trait]
impl<T: ControlProvider> ControlService for Service<T> {
    type SessionStream = BoxStream<'static, Result<wire::ProviderMessage, Status>>;

    async fn session(
        &self,
        request: Request<Streaming<wire::HostMessage>>,
    ) -> RpcResult<Self::SessionStream> {
        let mut incoming = request.into_inner();
        let first = tokio::select! {
            message = incoming.message() => message?,
            _ = self.shutdown.cancelled() => return Err(Status::unavailable("provider is shutting down")),
        };
        let Some(wire::host_message::Message::Handshake(request)) =
            first.and_then(|message| message.message)
        else {
            return Err(Status::failed_precondition(
                "the first session message must be a handshake",
            ));
        };
        if request.process_instance_id != self.process_instance_id {
            return Err(Status::failed_precondition("bootstrap instance mismatch"));
        }
        validation::protocol_version(&request.protocol_version)
            .map_err(|error| Status::failed_precondition(error.to_string()))?;
        for (value, name) in [
            (T::PROVIDER_ID, "provider ID"),
            (T::PROVIDER_VERSION, "provider version"),
        ] {
            text(value, name).map_err(|error| Status::data_loss(error.to_string()))?;
        }
        let handshake = wire::HandshakeResponse {
            provider_id: T::PROVIDER_ID.into(),
            provider_version: T::PROVIDER_VERSION.into(),
            process_instance_id: self.process_instance_id.clone(),
            protocol_version: PROTOCOL_VERSION.to_string(),
        };
        let (credentials, messages) = Credentials::connect(incoming, self.shutdown.clone());
        self.credentials
            .set(credentials)
            .map_err(|_| Status::already_exists("session already open"))?;
        let first = wire::ProviderMessage {
            message: Some(wire::provider_message::Message::Handshake(handshake)),
        };
        Ok(Response::new(
            tokio_stream::once(Ok(first)).chain(messages).boxed(),
        ))
    }

    async fn health(
        &self,
        request: Request<wire::HealthRequest>,
    ) -> RpcResult<wire::HealthResponse> {
        let health = within(deadline(&request), self.provider.health()).await;
        Ok(Response::new(encode_health(health)))
    }

    async fn describe_connection(
        &self,
        request: Request<wire::DescribeConnectionRequest>,
    ) -> RpcResult<wire::DescribeConnectionResponse> {
        let fields = within(deadline(&request), self.provider.describe_connection()).await;
        respond(fields.and_then(|fields| {
            let fields = encode_many(fields);
            validation::configuration_fields(&fields)?;
            Ok(wire::DescribeConnectionResult { fields })
        }))
    }

    async fn validate_connection(
        &self,
        request: Request<wire::ValidateConnectionRequest>,
    ) -> RpcResult<wire::ValidateConnectionResponse> {
        let deadline = deadline(&request);
        let request = request.into_inner();
        let configuration =
            self.configuration(request.settings, request.revision, request.secrets)?;
        let validation = self.provider.validate_connection(configuration);
        let problems = within(deadline, validation).await;
        respond(problems.and_then(|problems| {
            problems.iter().try_for_each(FieldProblem::validate)?;
            Ok(wire::ValidateConnectionResult {
                field_problems: encode_many(problems),
            })
        }))
    }

    async fn list_authentication_methods(
        &self,
        request: Request<wire::ListAuthenticationMethodsRequest>,
    ) -> RpcResult<wire::ListAuthenticationMethodsResponse> {
        let listing = self.provider.list_authentication_methods();
        let methods = within(deadline(&request), listing).await;
        respond(methods.and_then(|methods| {
            let methods = encode_many(methods);
            validation::authentication_methods(&methods)?;
            Ok(wire::ListAuthenticationMethodsResult { methods })
        }))
    }

    async fn start_authentication(
        &self,
        request: Request<wire::StartAuthenticationRequest>,
    ) -> RpcResult<wire::StartAuthenticationResponse> {
        let deadline = deadline(&request);
        let request = request.into_inner();
        validation::start_authentication_request(&request).map_err(rejected)?;
        let request = StartAuthenticationRequest {
            method: request.method,
            values: decode_many(request.values).map_err(rejected)?,
            credentials: self.credentials(request.revision, request.secrets)?,
        };
        let progress = within(deadline, self.provider.start_authentication(request)).await;
        respond(progress.and_then(|progress| Ok(encode_authentication(progress, None)?)))
    }

    async fn continue_authentication(
        &self,
        request: Request<wire::ContinueAuthenticationRequest>,
    ) -> RpcResult<wire::ContinueAuthenticationResponse> {
        let deadline = deadline(&request);
        let request = request.into_inner();
        validation::continue_authentication_request(&request).map_err(rejected)?;
        let request = ContinueAuthenticationRequest {
            authentication_id: request.authentication_id,
            values: decode_many(request.values).map_err(rejected)?,
            credentials: self.credentials(request.revision, request.secrets)?,
        };
        let id = request.authentication_id.clone();
        let progress = within(deadline, self.provider.continue_authentication(request)).await;
        respond(progress.and_then(|progress| Ok(encode_authentication(progress, Some(&id))?)))
    }

    async fn cancel_authentication(
        &self,
        request: Request<wire::CancelAuthenticationRequest>,
    ) -> RpcResult<wire::CancelAuthenticationResponse> {
        let deadline = deadline(&request);
        let request = request.into_inner();
        validation::authentication_id(&request.authentication_id).map_err(rejected)?;
        let request = CancelAuthenticationRequest {
            authentication_id: request.authentication_id,
            credentials: self.credentials(request.revision, request.secrets)?,
        };
        respond(within(deadline, self.provider.cancel_authentication(request)).await)
    }

    async fn open_connection(
        &self,
        request: Request<wire::OpenConnectionRequest>,
    ) -> RpcResult<wire::OpenConnectionResponse> {
        let deadline = deadline(&request);
        let request = request.into_inner();
        let configuration =
            self.configuration(request.settings, request.revision, request.secrets)?;
        let opened = within(deadline, self.provider.open_connection(configuration)).await;
        respond(opened.and_then(|opened| {
            Ok(checked(
                opened.into_wire(),
                validation::open_connection_result,
            )?)
        }))
    }

    async fn discover_libraries(
        &self,
        request: Request<wire::DiscoverLibrariesRequest>,
    ) -> RpcResult<wire::DiscoverLibrariesResponse> {
        let discovered = within(deadline(&request), self.provider.discover_libraries()).await;
        respond(discovered.and_then(|discovered| {
            Ok(checked(
                discovered.into_wire(),
                validation::discover_libraries_result,
            )?)
        }))
    }

    async fn read_image(
        &self,
        request: Request<wire::ReadImageRequest>,
    ) -> RpcResult<wire::ReadImageResponse> {
        let deadline = deadline(&request);
        let request = decode_image_request(request.into_inner()).map_err(rejected)?;
        let maximum_bytes = request.maximum_bytes;
        let image = self
            .shutdown
            .run_until_cancelled(async {
                let _permit = self
                    .image_reads
                    .acquire()
                    .await
                    .expect("image semaphore is never closed");
                within(deadline, self.provider.read_image(request)).await
            })
            .await
            .ok_or_else(|| Status::cancelled("provider is shutting down"))?;
        respond(image.and_then(|image| {
            Ok(checked(image.into_wire(), |image| {
                validation::image(image, maximum_bytes)
            })?)
        }))
    }

    async fn shutdown(
        &self,
        request: Request<wire::ShutdownRequest>,
    ) -> RpcResult<wire::ShutdownResponse> {
        let grace_period = request
            .into_inner()
            .grace_period
            .as_ref()
            .map(|period| decode_duration(period, "grace period"))
            .transpose()
            .map_err(rejected)?;
        self.shutdown.cancel();
        self.provider.shutdown(grace_period).await;
        Ok(Response::new(wire::ShutdownResponse {}))
    }
}

/// When the caller stops waiting, from the standard header that gRPC clients send.
fn deadline<T>(request: &Request<T>) -> Option<Instant> {
    let timeout = request.metadata().get("grpc-timeout")?.to_str().ok()?;
    Instant::now().checked_add(parse_timeout(timeout)?)
}

fn parse_timeout(timeout: &str) -> Option<Duration> {
    let (value, unit) = timeout.split_at_checked(timeout.len().checked_sub(1)?)?;
    let unit = match unit {
        "H" => Duration::from_secs(60 * 60),
        "M" => Duration::from_secs(60),
        "S" => Duration::from_secs(1),
        "m" => Duration::from_millis(1),
        "u" => Duration::from_micros(1),
        "n" => Duration::from_nanos(1),
        _ => return None,
    };
    unit.checked_mul(value.parse().ok()?)
}

/// Tells a provider's call how long it may take. Tonic itself ends it at the deadline.
async fn within<T>(deadline: Option<Instant>, call: impl Future<Output = T>) -> T {
    match deadline {
        Some(deadline) => DEADLINE.scope(deadline, call).await,
        None => call.await,
    }
}

fn rejected(error: ValidationError) -> Status {
    Status::invalid_argument(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_callers_timeout_can_be_in_any_unit() {
        for (timeout, expected) in [
            ("2H", Some(Duration::from_secs(7_200))),
            ("3M", Some(Duration::from_secs(180))),
            ("4S", Some(Duration::from_secs(4))),
            ("5000m", Some(Duration::from_secs(5))),
            ("6000000u", Some(Duration::from_secs(6))),
            ("70000000n", Some(Duration::from_millis(70))),
            ("", None),
            ("S", None),
            ("5", None),
            ("5x", None),
            ("-5S", None),
        ] {
            assert_eq!(parse_timeout(timeout), expected, "{timeout}");
        }
    }
}
