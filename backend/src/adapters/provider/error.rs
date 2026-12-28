use std::error::Error;

use trakkin_provider_sdk::control::ClientError;

use crate::{
    adapters::contract::AdapterCallError,
    error::{ApplicationError, ApplicationErrorCode, ApplicationRetryAdvice, IntoApplicationError},
    models::providers::ProviderLaunchError,
};

#[derive(Debug, thiserror::Error)]
pub enum AdapterProcessError {
    #[error(transparent)]
    Provider(#[from] ProviderLaunchError),
    #[error("adapter executable could not be started: {0}")]
    Io(#[from] std::io::Error),
    #[error("adapter bootstrap message is invalid: {0}")]
    BootstrapJson(#[from] serde_json::Error),
    #[error("adapter random generation failed: {0}")]
    Random(#[from] getrandom::Error),
    #[error("adapter process instance ID is invalid")]
    InvalidProcessInstanceId,
    #[error("adapter child {0} pipe is unavailable")]
    MissingChildPipe(&'static str),
    #[error("adapter did not become ready before the deadline")]
    ReadyTimeout,
    #[error("adapter exited without a ready message")]
    MissingReadyMessage,
    #[error("adapter ready message exceeds the size limit")]
    ReadyMessageTooLarge,
    #[error("adapter ready message failed validation")]
    InvalidReadyMessage,
    #[error("adapter launch token is invalid")]
    InvalidLaunchToken,
    #[error("adapter RPC {0} exceeded its deadline")]
    RpcTimeout(&'static str),
    #[error("adapter transport failed: {0}")]
    Transport(#[from] tonic::transport::Error),
    #[error("adapter RPC failed: {0}")]
    Rpc(#[source] tonic::Status),
    #[error("adapter control client configuration is invalid")]
    InvalidControlConfiguration,
    #[error("adapter control request {0} failed validation")]
    InvalidControlRequest(&'static str),
    #[error("adapter handshake failed validation")]
    InvalidHandshake,
    #[error("adapter could not be killed and reaped before the deadline")]
    ShutdownTimeout,
    #[error("adapter activation probe did not shut down gracefully")]
    ProbeShutdown,
    #[error("adapter response failed validation: {0}")]
    InvalidResponse(&'static str),
    #[error("adapter rejected the request: {0}")]
    Adapter(#[source] Box<AdapterCallError>),
    #[error("adapter connection is not open")]
    ConnectionNotOpen,
    #[error("adapter exited unsuccessfully with status {0:?}")]
    UnexpectedExit(Option<i32>),
}

impl AdapterProcessError {
    pub(super) fn control(operation: &'static str, error: ClientError) -> Self {
        match error {
            ClientError::Request(_) => Self::InvalidControlRequest(operation),
            ClientError::Response(_) => Self::InvalidResponse(operation),
            ClientError::Provider(failure) => Self::Adapter(Box::new(failure)),
            ClientError::Transport(status) if timed_out(&status) => {
                tracing::warn!(
                    event.name = "provider.rpc_timed_out",
                    rpc.method = operation,
                    "Provider RPC timed out"
                );
                Self::RpcTimeout(operation)
            }
            ClientError::Transport(status) => Self::Rpc(status),
        }
    }
}

impl IntoApplicationError for AdapterProcessError {
    fn into_application_error(self) -> ApplicationError {
        match self {
            Self::RpcTimeout(_) | Self::ReadyTimeout => ApplicationError::provider(
                ApplicationErrorCode::ProviderUnavailable,
                "The provider did not respond in time. Try again.",
                "provider_timeout",
                Vec::new(),
                ApplicationRetryAdvice {
                    retryable: true,
                    after: None,
                },
            ),
            Self::Transport(_)
            | Self::MissingReadyMessage
            | Self::UnexpectedExit(_)
            | Self::ConnectionNotOpen => ApplicationError::new(
                ApplicationErrorCode::ProviderUnavailable,
                "The provider disconnected.",
            ),
            Self::Rpc(status)
                if matches!(
                    status.code(),
                    tonic::Code::Unavailable | tonic::Code::DeadlineExceeded
                ) =>
            {
                ApplicationError::new(
                    ApplicationErrorCode::ProviderUnavailable,
                    "The provider did not respond.",
                )
            }
            _ => ApplicationError::internal("connection adapter operation failed"),
        }
    }
}

fn timed_out(status: &tonic::Status) -> bool {
    if status.code() == tonic::Code::DeadlineExceeded {
        return true;
    }
    let mut source = status.source();
    while let Some(error) = source {
        if error.is::<tonic::TimeoutExpired>() {
            return true;
        }
        source = error.source();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_has_retryable_public_details() {
        let error = AdapterProcessError::RpcTimeout("ValidateConnection").into_application_error();
        assert_eq!(error.code, ApplicationErrorCode::ProviderUnavailable);
        assert_eq!(error.provider_code(), Some("provider_timeout"));
        assert!(error.retry().is_some_and(|retry| retry.retryable));
        assert!(!error.message.contains("ValidateConnection"));
    }

    #[test]
    fn local_deadline_is_distinct_from_peer_cancellation() {
        let local = tonic::Status::from_error(Box::new(tonic::TimeoutExpired(())));
        assert!(matches!(
            AdapterProcessError::control("Health", ClientError::Transport(local)),
            AdapterProcessError::RpcTimeout("Health")
        ));
        let cancelled = tonic::Status::cancelled("Timeout expired");
        assert!(matches!(
            AdapterProcessError::control("Health", ClientError::Transport(cancelled)),
            AdapterProcessError::Rpc(status) if status.code() == tonic::Code::Cancelled
        ));
    }
}
