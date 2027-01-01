use std::time::Duration;

use futures_util::StreamExt;
use prost::Message;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::sync::CancellationToken;
use tonic::{
    Request, Status,
    body::Body as RequestBody,
    client::GrpcService,
    codegen::{Body, Bytes, StdError},
    transport::Channel,
};

use super::{
    AuthenticationMethod, AuthenticationProgress, CancelAuthenticationRequest, ConfigurationField,
    ConfigurationValue, ConnectionConfiguration, ContinueAuthenticationRequest,
    DiscoverLibrariesResult, FieldProblem, Handshake, Health, Image, Key, MAX_RESPONSE_BYTES,
    OpenConnectionResult, ReadImageRequest, Secrets, Session, StartAuthenticationRequest,
    codec::{
        check_message_size, decode_authentication, decode_health, encode_duration,
        encode_image_request,
    },
    validation,
    wire::{self, control_service_client::ControlServiceClient},
};
use crate::{
    ClientError, LaunchToken, PROTOCOL_VERSION,
    client::{accept, authorized, await_response},
    codec::{Wire, decode_many, encode_many},
    common::{MAX_MESSAGE_BYTES, ValidationError, key, text, time::MAX_DURATION_SECONDS},
};

#[derive(Clone)]
pub struct Client<T = Channel> {
    client: ControlServiceClient<T>,
    token: LaunchToken,
    timeout: Duration,
    shutdown: CancellationToken,
}

macro_rules! call {
    ($self:ident, $method:ident, $message:expr) => {{
        let response = call!($self, unbounded $method, $message);
        check_message_size(&response).map_err(ClientError::Response)?;
        response
    }};
    ($self:ident, unbounded $method:ident, $message:expr) => {{
        let request = $self.request($message)?;
        await_response($self.timeout, $self.client.$method(request)).await?
    }};
}

impl<T> Client<T>
where
    T: GrpcService<RequestBody>,
    T::Error: Into<StdError>,
    T::ResponseBody: Body<Data = Bytes> + Send + 'static,
    <T::ResponseBody as Body>::Error: Into<StdError> + Send,
{
    pub fn new(channel: T, token: LaunchToken, timeout: Duration) -> Result<Self, ValidationError> {
        if timeout.is_zero() || timeout.as_secs() > MAX_DURATION_SECONDS {
            return Err(ValidationError::Invalid("request timeout"));
        }
        Ok(Self {
            client: ControlServiceClient::new(channel)
                .max_decoding_message_size(MAX_RESPONSE_BYTES)
                .max_encoding_message_size(MAX_MESSAGE_BYTES),
            token,
            timeout,
            shutdown: CancellationToken::new(),
        })
    }

    fn request<M: Message>(&self, message: M) -> Result<Request<M>, ClientError> {
        check_message_size(&message).map_err(ClientError::Request)?;
        Ok(authorized(message, &self.token, self.timeout))
    }

    pub async fn session(
        &mut self,
        process_instance_id: &str,
    ) -> Result<(Handshake, Session), ClientError> {
        text(process_instance_id, "process instance ID").map_err(ClientError::Request)?;
        let hello = wire::HostMessage {
            message: Some(wire::host_message::Message::Handshake(
                wire::HandshakeRequest {
                    process_instance_id: process_instance_id.into(),
                    protocol_version: PROTOCOL_VERSION.to_string(),
                },
            )),
        };
        check_message_size(&hello).map_err(ClientError::Request)?;
        let (outgoing, messages) = mpsc::channel(8);
        let stream = tokio_stream::once(hello)
            .chain(ReceiverStream::new(messages))
            .take_until(self.shutdown.clone().cancelled_owned());
        let mut request = Request::new(stream);
        self.token.apply(&mut request);

        // A gRPC deadline on the request would also end the credential stream.
        let (first, incoming) = tokio::time::timeout(self.timeout, async {
            let mut incoming = self.client.session(request).await?.into_inner();
            let first = incoming.message().await?;
            Ok::<_, Status>((first, incoming))
        })
        .await
        .map_err(|_| Status::deadline_exceeded("timed out waiting for the session handshake"))??;
        let first = first.ok_or(ClientError::Response(ValidationError::Missing(
            "session handshake",
        )))?;
        check_message_size(&first).map_err(ClientError::Response)?;
        let Some(wire::provider_message::Message::Handshake(response)) = first.message else {
            return Err(ClientError::Response(ValidationError::Unexpected(
                "first session message",
            )));
        };
        let handshake =
            decode_handshake(response, process_instance_id).map_err(ClientError::Response)?;
        Ok((handshake, Session { outgoing, incoming }))
    }

    pub async fn health(&mut self) -> Result<Health, ClientError> {
        let response = call!(self, health, wire::HealthRequest {});
        decode_health(response).map_err(ClientError::Response)
    }

    pub async fn describe_connection(&mut self) -> Result<Vec<ConfigurationField>, ClientError> {
        let response = call!(
            self,
            describe_connection,
            wire::DescribeConnectionRequest {}
        );
        accept(response, |description| {
            validation::configuration_fields(&description.fields)?;
            decode_many(description.fields)
        })
    }

    pub async fn validate_connection(
        &mut self,
        configuration: ConnectionConfiguration<Secrets>,
    ) -> Result<Vec<FieldProblem>, ClientError> {
        let response = call!(
            self,
            validate_connection,
            wire::ValidateConnectionRequest {
                settings: encode_values(configuration.settings)?,
                revision: configuration.credentials.revision,
                secrets: encode_secrets(configuration.credentials)?,
            }
        );
        accept(response, |validated| {
            let problems: Vec<FieldProblem> = decode_many(validated.field_problems)?;
            problems.iter().try_for_each(FieldProblem::validate)?;
            Ok(problems)
        })
    }

    pub async fn list_authentication_methods(
        &mut self,
    ) -> Result<Vec<AuthenticationMethod>, ClientError> {
        let response = call!(
            self,
            list_authentication_methods,
            wire::ListAuthenticationMethodsRequest {}
        );
        accept(response, |listed| {
            validation::authentication_methods(&listed.methods)?;
            decode_many(listed.methods)
        })
    }

    pub async fn start_authentication(
        &mut self,
        request: StartAuthenticationRequest<Secrets>,
    ) -> Result<AuthenticationProgress, ClientError> {
        let request = wire::StartAuthenticationRequest {
            method: request.method,
            values: encode_many(request.values),
            revision: request.credentials.revision,
            secrets: encode_secrets(request.credentials)?,
        };
        validation::start_authentication_request(&request).map_err(ClientError::Request)?;
        let response = call!(self, start_authentication, request);
        accept(response, |progress| decode_authentication(progress, None))
    }

    pub async fn continue_authentication(
        &mut self,
        request: ContinueAuthenticationRequest<Secrets>,
    ) -> Result<AuthenticationProgress, ClientError> {
        let request = wire::ContinueAuthenticationRequest {
            authentication_id: request.authentication_id,
            values: encode_many(request.values),
            revision: request.credentials.revision,
            secrets: encode_secrets(request.credentials)?,
        };
        validation::continue_authentication_request(&request).map_err(ClientError::Request)?;
        let id = request.authentication_id.clone();
        let response = call!(self, continue_authentication, request);
        accept(response, |progress| {
            decode_authentication(progress, Some(&id))
        })
    }

    pub async fn cancel_authentication(
        &mut self,
        request: CancelAuthenticationRequest<Secrets>,
    ) -> Result<(), ClientError> {
        validation::authentication_id(&request.authentication_id).map_err(ClientError::Request)?;
        let response = call!(
            self,
            cancel_authentication,
            wire::CancelAuthenticationRequest {
                authentication_id: request.authentication_id,
                revision: request.credentials.revision,
                secrets: encode_secrets(request.credentials)?,
            }
        );
        accept(response, Ok)
    }

    pub async fn open_connection(
        &mut self,
        configuration: ConnectionConfiguration<Secrets>,
    ) -> Result<OpenConnectionResult, ClientError> {
        let response = call!(
            self,
            open_connection,
            wire::OpenConnectionRequest {
                settings: encode_values(configuration.settings)?,
                revision: configuration.credentials.revision,
                secrets: encode_secrets(configuration.credentials)?,
            }
        );
        accept(response, |opened| {
            validation::open_connection_result(&opened)?;
            Wire::from_wire(opened)
        })
    }

    pub async fn discover_libraries(
        &mut self,
        account_keys: &[Key],
    ) -> Result<DiscoverLibrariesResult, ClientError> {
        if account_keys.is_empty() {
            return Err(ClientError::Request(ValidationError::Empty(
                "list of accounts",
            )));
        }
        for account in account_keys {
            key(Some(account), "key of an account").map_err(ClientError::Request)?;
        }
        let response = call!(self, discover_libraries, wire::DiscoverLibrariesRequest {});
        accept(response, |discovered| {
            validation::discover_libraries_result(&discovered)?;
            let discovered = DiscoverLibrariesResult::from_wire(discovered)?;
            discovered.validate_accounts(account_keys)?;
            Ok(discovered)
        })
    }

    pub async fn read_image(&mut self, request: ReadImageRequest) -> Result<Image, ClientError> {
        let maximum_bytes = request.maximum_bytes;
        let request = encode_image_request(request).map_err(ClientError::Request)?;
        let response = call!(self, unbounded read_image, request);
        accept(response, |image| {
            validation::image(&image, maximum_bytes)?;
            Wire::from_wire(image)
        })
    }

    pub async fn shutdown(&mut self, grace_period: Option<Duration>) -> Result<(), ClientError> {
        let grace_period = grace_period
            .map(|period| encode_duration(period, "grace period"))
            .transpose()
            .map_err(ClientError::Request)?;
        // The credential store may still own the session while the provider drains its RPCs.
        self.shutdown.cancel();
        call!(self, shutdown, wire::ShutdownRequest { grace_period });
        Ok(())
    }
}

fn encode_values(
    values: Vec<ConfigurationValue>,
) -> Result<Vec<wire::ConfigurationValue>, ClientError> {
    let values = encode_many(values);
    validation::configuration_values(&values).map_err(ClientError::Request)?;
    Ok(values)
}

fn encode_secrets(credentials: Secrets) -> Result<Vec<wire::SecretValue>, ClientError> {
    let secrets = encode_many(credentials.values);
    validation::secrets(credentials.revision, &secrets).map_err(ClientError::Request)?;
    Ok(secrets)
}

fn decode_handshake(
    response: wire::HandshakeResponse,
    process_instance_id: &str,
) -> Result<Handshake, ValidationError> {
    let protocol_version = validation::protocol_version(&response.protocol_version)?;
    if response.process_instance_id != process_instance_id {
        return Err(ValidationError::Unexpected("process instance ID"));
    }
    text(&response.provider_id, "provider ID")?;
    text(&response.provider_version, "provider version")?;
    Ok(Handshake {
        provider_id: response.provider_id,
        provider_version: response.provider_version,
        process_instance_id: response.process_instance_id,
        protocol_version,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::AuthenticationState;

    #[test]
    fn a_malformed_sign_in_is_not_a_provider_rejection() {
        use wire::{AuthenticationStatus as Status, start_authentication_response::Outcome};

        let respond = |outcome| {
            accept(wire::StartAuthenticationResponse { outcome }, |progress| {
                decode_authentication(progress, None)
            })
        };
        let pending = wire::AuthenticationProgress {
            authentication_id: "attempt".into(),
            status: Status::InputRequired as i32,
            prompt: Some(wire::AuthenticationPrompt::default()),
            ..Default::default()
        };
        let cancelled = wire::AuthenticationProgress {
            authentication_id: pending.authentication_id.clone(),
            status: Status::Cancelled as i32,
            ..Default::default()
        };
        for progress in [
            wire::AuthenticationProgress {
                prompt: None,
                ..pending.clone()
            },
            wire::AuthenticationProgress {
                retry_after: Some(prost_types::Duration {
                    seconds: 0,
                    nanos: -1,
                }),
                ..pending.clone()
            },
            wire::AuthenticationProgress {
                status: Status::Unspecified as i32,
                ..cancelled.clone()
            },
            wire::AuthenticationProgress {
                prompt: Some(wire::AuthenticationPrompt::default()),
                ..cancelled.clone()
            },
        ] {
            assert!(matches!(
                respond(Some(Outcome::Result(progress))),
                Err(ClientError::Response(_))
            ));
        }
        for outcome in [None, Some(Outcome::Failure(Default::default()))] {
            assert!(matches!(respond(outcome), Err(ClientError::Response(_))));
        }
        let unknown = wire::AuthenticationProgress {
            status: i32::MAX,
            ..cancelled
        };
        let progress = respond(Some(Outcome::Result(unknown))).unwrap();
        assert_eq!(progress.state, AuthenticationState::Unsupported);
    }
}
