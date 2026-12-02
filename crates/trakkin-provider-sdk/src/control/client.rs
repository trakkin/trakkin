use std::{future::Future, time::Duration};

use prost::Message;
use tonic::{
    Request, Response, Status,
    codegen::{Body, Bytes, StdError},
    transport::Channel,
};

use super::{
    ControlResult, Failure, MAXIMUM_RESPONSE_BYTES, codec::*, model::*, validation,
    validation::ValidationError, wire,
};
use crate::{LaunchToken, PROTOCOL_VERSION};
use wire::control_service_client::ControlServiceClient;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("invalid control request: {0}")]
    Request(ValidationError),
    #[error("invalid control response: {0}")]
    Response(ValidationError),
    #[error(transparent)]
    Provider(#[from] Failure),
    #[error(transparent)]
    Transport(#[from] Status),
}

#[derive(Clone)]
pub struct Client<T = Channel> {
    client: ControlServiceClient<T>,
    token: LaunchToken,
    timeout: Duration,
}

async fn await_response<T>(
    timeout: Duration,
    rpc: impl Future<Output = Result<Response<T>, Status>>,
) -> Result<T, Status> {
    let response = tokio::time::timeout(timeout, rpc)
        .await
        .map_err(|_| Status::deadline_exceeded("provider control deadline elapsed"))??;
    Ok(response.into_inner())
}

macro_rules! call {
    ($self:ident, $method:ident, $message:expr) => {
        call!($self, $method, $message, MAXIMUM_MESSAGE_BYTES)
    };
    ($self:ident, $method:ident, $message:expr, $limit:expr) => {{
        let request = $self.request($message)?;
        let response = await_response($self.timeout, $self.client.$method(request)).await?;
        check_message_size(&response, $limit).map_err(ClientError::Response)?;
        response
    }};
}

fn encode_secrets(credentials: Secrets) -> Result<Vec<wire::SecretValue>, ClientError> {
    let secrets = encode_many(credentials.values);
    validation::secrets(credentials.revision, &secrets).map_err(ClientError::Request)?;
    Ok(secrets)
}

fn finish<T>(result: Result<ControlResult<T>, ValidationError>) -> Result<T, ClientError> {
    Ok(result.map_err(ClientError::Response)??)
}

impl<T> Client<T>
where
    T: tonic::client::GrpcService<tonic::body::Body>,
    T::Error: Into<StdError>,
    T::ResponseBody: Body<Data = Bytes> + Send + 'static,
    <T::ResponseBody as Body>::Error: Into<StdError> + Send,
{
    pub fn new(channel: T, token: LaunchToken, timeout: Duration) -> Result<Self, ValidationError> {
        if timeout.is_zero() || timeout.as_secs() > crate::common::time::MAX_DURATION_SECONDS {
            return Err(ValidationError::Invalid("control RPC timeout"));
        }
        Ok(Self {
            client: ControlServiceClient::new(channel)
                .max_decoding_message_size(MAXIMUM_RESPONSE_BYTES)
                .max_encoding_message_size(MAXIMUM_MESSAGE_BYTES),
            token,
            timeout,
        })
    }

    fn request<M: Message>(&self, message: M) -> Result<Request<M>, ClientError> {
        check_message_size(&message, MAXIMUM_MESSAGE_BYTES).map_err(ClientError::Request)?;
        let mut request = Request::new(message);
        self.token.apply(&mut request);
        request.set_timeout(self.timeout);
        Ok(request)
    }

    pub async fn handshake(&mut self, process_instance_id: &str) -> Result<Handshake, ClientError> {
        validation::non_empty_text(process_instance_id, "process instance ID")
            .map_err(ClientError::Request)?;
        let response = call!(
            self,
            handshake,
            wire::HandshakeRequest {
                process_instance_id: process_instance_id.into(),
                protocol_version: PROTOCOL_VERSION.to_string(),
            }
        );
        let protocol_version = validation::protocol_version(&response.protocol_version)
            .map_err(ClientError::Response)?;
        if response.process_instance_id != process_instance_id {
            return Err(ClientError::Response(ValidationError::Invalid(
                "handshake process instance ID",
            )));
        }
        validation::non_empty_text(&response.provider_id, "provider ID")
            .map_err(ClientError::Response)?;
        validation::non_empty_text(&response.provider_version, "provider version")
            .map_err(ClientError::Response)?;
        Ok(Handshake {
            provider_id: response.provider_id,
            provider_version: response.provider_version,
            process_instance_id: response.process_instance_id,
            protocol_version,
        })
    }

    pub async fn session(&mut self) -> Result<super::Session, ClientError> {
        let (outgoing, messages) = tokio::sync::mpsc::channel(8);
        let mut request = Request::new(tokio_stream::wrappers::ReceiverStream::new(messages));
        self.token.apply(&mut request);
        let incoming = await_response(self.timeout, self.client.session(request)).await?;
        Ok(super::Session { outgoing, incoming })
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
        finish(decode_outcome(response, |mut value| {
            value
                .fields
                .retain(|field| wire::ConfigurationValueKind::try_from(field.value_kind).is_ok());
            validation::configuration_fields(&value.fields)?;
            decode_many(value.fields)
        }))
    }

    pub async fn validate_connection(
        &mut self,
        configuration: ConnectionConfiguration<Secrets>,
    ) -> Result<Vec<FieldProblem>, ClientError> {
        let settings = encode_many(configuration.settings);
        validation::configuration_values(&settings).map_err(ClientError::Request)?;
        let revision = configuration.credentials.revision;
        let secrets = encode_secrets(configuration.credentials)?;
        let response = call!(
            self,
            validate_connection,
            wire::ValidateConnectionRequest {
                settings,
                secrets,
                revision
            }
        );
        finish(decode_outcome(response, |value| {
            validation::field_problems(&value.field_problems)?;
            decode_many(value.field_problems)
        }))
    }

    pub async fn list_authentication_methods(
        &mut self,
    ) -> Result<Vec<AuthenticationMethod>, ClientError> {
        let response = call!(
            self,
            list_authentication_methods,
            wire::ListAuthenticationMethodsRequest {}
        );
        finish(decode_outcome(response, |mut value| {
            value.methods.retain(|method| known_fields(&method.fields));
            validation::authentication_methods(&value.methods)?;
            decode_many(value.methods)
        }))
    }

    pub async fn start_authentication(
        &mut self,
        request: StartAuthenticationRequest<Secrets>,
    ) -> Result<AuthenticationProgress, ClientError> {
        let message = checked(
            wire::StartAuthenticationRequest {
                method: request.method,
                values: encode_many(request.values),
                revision: request.credentials.revision,
                secrets: encode_secrets(request.credentials)?,
            },
            start_authentication_request,
        )
        .map_err(ClientError::Request)?;
        let response = call!(self, start_authentication, message);
        finish(decode_outcome(response, |value| {
            decode_authentication(value, None)
        }))
    }

    pub async fn continue_authentication(
        &mut self,
        request: ContinueAuthenticationRequest<Secrets>,
    ) -> Result<AuthenticationProgress, ClientError> {
        let authentication_id = request.authentication_id.clone();
        let message = checked(
            wire::ContinueAuthenticationRequest {
                authentication_id: request.authentication_id,
                values: encode_many(request.values),
                revision: request.credentials.revision,
                secrets: encode_secrets(request.credentials)?,
            },
            continue_authentication_request,
        )
        .map_err(ClientError::Request)?;
        let response = call!(self, continue_authentication, message);
        finish(decode_outcome(response, |value| {
            decode_authentication(value, Some(&authentication_id))
        }))
    }

    pub async fn cancel_authentication(
        &mut self,
        command: CancelAuthenticationRequest<Secrets>,
    ) -> Result<(), ClientError> {
        validation::non_empty_text(&command.authentication_id, "authentication ID")
            .map_err(ClientError::Request)?;
        let response = call!(
            self,
            cancel_authentication,
            wire::CancelAuthenticationRequest {
                authentication_id: command.authentication_id,
                revision: command.credentials.revision,
                secrets: encode_secrets(command.credentials)?,
            }
        );
        finish(decode_outcome(response, Ok))
    }

    pub async fn open_connection(
        &mut self,
        configuration: ConnectionConfiguration<Secrets>,
    ) -> Result<OpenConnectionResult, ClientError> {
        let settings = encode_many(configuration.settings);
        validation::configuration_values(&settings).map_err(ClientError::Request)?;
        let revision = configuration.credentials.revision;
        let secrets = encode_secrets(configuration.credentials)?;
        let response = call!(
            self,
            open_connection,
            wire::OpenConnectionRequest {
                settings,
                secrets,
                revision
            }
        );
        finish(decode_outcome(response, |value| {
            validation::open_connection_result(&value)?;
            decode(value)
        }))
    }

    pub async fn discover_sources(
        &mut self,
        account_keys: &[Key],
    ) -> Result<DiscoverSourcesResult, ClientError> {
        if account_keys.is_empty() {
            return Err(ClientError::Request(ValidationError::Empty(
                "open account keys",
            )));
        }
        for key in account_keys {
            validation::key(key, "open account key").map_err(ClientError::Request)?;
        }
        let response = call!(self, discover_sources, wire::DiscoverSourcesRequest {});
        finish(decode_outcome(response, |mut value| {
            for source in &mut value.sources {
                if wire::SourceAvailability::try_from(source.availability).is_err() {
                    source.availability = wire::SourceAvailability::Unavailable as i32;
                }
            }
            validation::discover_sources_result(&value)?;
            let result: DiscoverSourcesResult = decode(value)?;
            result.validate_accounts(account_keys)?;
            Ok(result)
        }))
    }

    pub async fn read_asset(
        &mut self,
        request: ReadAssetRequest,
        allowed_content_types: &[String],
    ) -> Result<ReadAssetResult, ClientError> {
        if allowed_content_types.is_empty() {
            return Err(ClientError::Request(ValidationError::Empty(
                "allowed asset content types",
            )));
        }
        let maximum_bytes = request.maximum_bytes;
        let message = encode_asset_request(request).map_err(ClientError::Request)?;
        let response = call!(self, read_asset, message, MAXIMUM_RESPONSE_BYTES);
        finish(decode_outcome(response, |value| {
            decode_asset(value, maximum_bytes, allowed_content_types)
        }))
    }

    pub async fn shutdown(&mut self, grace_period: Option<Duration>) -> Result<(), ClientError> {
        let grace_period = grace_period
            .map(|value| encode_duration(value, "shutdown grace period"))
            .transpose()
            .map_err(ClientError::Request)?;
        call!(self, shutdown, wire::ShutdownRequest { grace_period });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_pending_control_rpc_expires_as_a_transport_failure() {
        let result = await_response(
            Duration::from_millis(1),
            std::future::pending::<Result<Response<()>, Status>>(),
        )
        .await;
        assert_eq!(result.unwrap_err().code(), tonic::Code::DeadlineExceeded);
    }

    #[test]
    fn malformed_wire_authentication_is_not_a_provider_rejection() {
        use wire::{AuthenticationStatus as State, start_authentication_response::Outcome};
        let pending = wire::AuthenticationProgress {
            authentication_id: "attempt".into(),
            status: State::InputRequired as i32,
            prompt: Some(wire::AuthenticationPrompt::default()),
            ..Default::default()
        };
        let cancelled = wire::AuthenticationProgress {
            authentication_id: pending.authentication_id.clone(),
            status: State::Cancelled as i32,
            ..Default::default()
        };
        for value in [
            wire::AuthenticationProgress {
                prompt: None,
                ..pending.clone()
            },
            wire::AuthenticationProgress {
                retry_after: Some(prost_types::Duration {
                    seconds: 0,
                    nanos: -1,
                }),
                ..pending
            },
            wire::AuthenticationProgress {
                status: State::Unspecified as i32,
                ..cancelled.clone()
            },
            wire::AuthenticationProgress {
                prompt: Some(wire::AuthenticationPrompt::default()),
                ..cancelled
            },
        ] {
            assert!(matches!(
                finish(decode_outcome(
                    wire::StartAuthenticationResponse {
                        outcome: Some(Outcome::Result(value))
                    },
                    |value| decode_authentication(value, None)
                )),
                Err(ClientError::Response(_))
            ));
        }
        let unknown = wire::AuthenticationProgress {
            status: i32::MAX,
            authentication_id: "attempt".into(),
            ..Default::default()
        };
        assert_eq!(
            decode_authentication(unknown, None).unwrap().state,
            AuthenticationState::Unsupported
        );
        for outcome in [None, Some(Outcome::Failure(Default::default()))] {
            assert!(matches!(
                finish(decode_outcome(
                    wire::StartAuthenticationResponse { outcome },
                    |value| decode_authentication(value, None)
                )),
                Err(ClientError::Response(_))
            ));
        }
    }

    #[test]
    fn asset_codec_checks_length_hash_and_cache_control_against_untrusted_wire() {
        let value = encode_asset(
            ReadAssetResult {
                content: vec![0, 128, 255],
                content_type: "image/png".into(),
                cache_control: "private".into(),
            },
            3,
        )
        .unwrap();
        let types = ["image/png".into()];
        assert!(decode_asset(value.clone(), 3, &types).is_ok());
        assert_eq!(
            decode_asset(value.clone(), 2, &types),
            Err(ValidationError::AssetTooLarge {
                actual: 3,
                maximum: 2
            })
        );
        assert_eq!(
            decode_asset(
                wire::ReadAssetResult {
                    full_length: 2,
                    ..value.clone()
                },
                3,
                &types
            ),
            Err(ValidationError::AssetLengthMismatch)
        );
        assert_eq!(
            decode_asset(
                wire::ReadAssetResult {
                    content: vec![0, 128, 0],
                    ..value.clone()
                },
                3,
                &types
            ),
            Err(ValidationError::AssetHash)
        );
        assert_eq!(
            decode_asset(
                wire::ReadAssetResult {
                    cache_control: "private\ninvalid".into(),
                    ..value
                },
                3,
                &types
            ),
            Err(ValidationError::Invalid("asset cache control"))
        );
    }
}
