use std::error::Error;

use trakkin_provider_sdk::{
    ClientError,
    common::{Failure, FailureKind},
};

use crate::{
    error::{
        ApplicationError, ApplicationErrorCode, ApplicationFieldProblem, ApplicationRetryAdvice,
        ApplicationRetryAfter,
    },
    models::providers::ProviderLaunchError,
};

#[derive(Debug, thiserror::Error)]
pub enum ProviderProcessError {
    #[error(transparent)]
    Provider(#[from] ProviderLaunchError),
    #[error("provider executable could not be started: {0}")]
    Io(#[from] std::io::Error),
    #[error("provider bootstrap message is invalid: {0}")]
    BootstrapJson(#[from] serde_json::Error),
    #[error("provider random generation failed: {0}")]
    Random(#[from] getrandom::Error),
    #[error("provider process instance ID is invalid")]
    InvalidProcessInstanceId,
    #[error("provider child {0} pipe is unavailable")]
    MissingChildPipe(&'static str),
    #[error("provider did not become ready before the deadline")]
    ReadyTimeout,
    #[error("provider exited without a ready message")]
    MissingReadyMessage,
    #[error("provider ready message exceeds the size limit")]
    ReadyMessageTooLarge,
    #[error("provider ready message failed validation")]
    InvalidReadyMessage,
    #[error("provider launch token is invalid")]
    InvalidLaunchToken,
    #[error("provider RPC {0} exceeded its deadline")]
    RpcTimeout(&'static str),
    #[error("provider transport failed: {0}")]
    Transport(#[from] tonic::transport::Error),
    #[error("provider RPC failed: {0}")]
    Rpc(#[source] tonic::Status),
    #[error("provider control client configuration is invalid")]
    InvalidControlConfiguration,
    #[error("provider control request {0} failed validation")]
    InvalidControlRequest(&'static str),
    #[error("provider handshake failed validation")]
    InvalidHandshake,
    #[error("provider could not be killed and reaped before the deadline")]
    ShutdownTimeout,
    #[error("provider activation probe did not shut down gracefully")]
    ProbeShutdown,
    #[error("provider response failed validation: {0}")]
    InvalidResponse(&'static str),
    #[error("provider rejected the request: {0}")]
    Rejected(#[source] Box<Failure>),
    #[error("provider connection is not open")]
    ConnectionNotOpen,
    #[error("provider exited unsuccessfully with status {0:?}")]
    UnexpectedExit(Option<i32>),
}

impl ProviderProcessError {
    pub(super) fn control(operation: &'static str, error: ClientError) -> Self {
        match error {
            ClientError::Request(_) => Self::InvalidControlRequest(operation),
            ClientError::Response(_) => Self::InvalidResponse(operation),
            ClientError::Provider(failure) => Self::Rejected(Box::new(failure)),
            ClientError::Transport(status) if timed_out(&status) => {
                tracing::warn!(
                    event.name = "provider.rpc_timed_out",
                    rpc.method = operation,
                    "provider RPC timed out"
                );
                Self::RpcTimeout(operation)
            }
            ClientError::Transport(status) => Self::Rpc(status),
        }
    }
}

impl From<ProviderProcessError> for ApplicationError {
    fn from(error: ProviderProcessError) -> Self {
        match error {
            ProviderProcessError::RpcTimeout(_) | ProviderProcessError::ReadyTimeout => {
                Self::provider(
                    ApplicationErrorCode::ProviderUnavailable,
                    "The provider did not respond in time. Try again.",
                    "provider_timeout",
                    Vec::new(),
                    ApplicationRetryAdvice {
                        retryable: true,
                        after: None,
                    },
                )
            }
            ProviderProcessError::Transport(_)
            | ProviderProcessError::MissingReadyMessage
            | ProviderProcessError::UnexpectedExit(_)
            | ProviderProcessError::ConnectionNotOpen => Self::new(
                ApplicationErrorCode::ProviderUnavailable,
                "The provider disconnected.",
            ),
            ProviderProcessError::Rpc(status) => status.into(),
            error => {
                tracing::error!(%error, "provider call failed");
                Self::internal("The provider couldn't complete the request.")
            }
        }
    }
}

impl From<tonic::Status> for ApplicationError {
    fn from(status: tonic::Status) -> Self {
        if matches!(
            status.code(),
            tonic::Code::Unavailable | tonic::Code::DeadlineExceeded
        ) {
            return Self::new(
                ApplicationErrorCode::ProviderUnavailable,
                "The provider did not respond.",
            );
        }
        tracing::error!(%status, "provider call failed");
        Self::internal("The provider couldn't complete the request.")
    }
}

impl From<Failure> for ApplicationError {
    fn from(failure: Failure) -> Self {
        let code = match failure.kind {
            FailureKind::InvalidInput => ApplicationErrorCode::ProviderInvalidInput,
            FailureKind::Authentication => ApplicationErrorCode::ProviderAuthenticationFailed,
            FailureKind::Permission => ApplicationErrorCode::ProviderAuthorizationFailed,
            FailureKind::RateLimited => ApplicationErrorCode::ProviderRateLimited,
            FailureKind::Unavailable => ApplicationErrorCode::ProviderUnavailable,
            FailureKind::Conflict => ApplicationErrorCode::ProviderConflict,
            FailureKind::Unsupported => ApplicationErrorCode::ProviderUnsupported,
            FailureKind::InvalidData => ApplicationErrorCode::InvalidProviderData,
            FailureKind::Internal => ApplicationErrorCode::ProviderInternal,
        };
        let problems = failure
            .field_problems
            .into_iter()
            .map(|problem| ApplicationFieldProblem {
                path: problem.path,
                code: problem.code,
                message: problem.message,
            })
            .collect();
        let retry = ApplicationRetryAdvice {
            retryable: failure.retry.is_retryable(),
            after: failure.retry.delay().map(|delay| ApplicationRetryAfter {
                seconds: delay.as_secs() as i64,
                nanoseconds: delay.subsec_nanos() as i32,
            }),
        };
        Self::provider(code, failure.message, failure.code, problems, retry)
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
    fn a_timeout_can_be_retried_and_is_not_a_cancelled_call() {
        for local in [
            tonic::Status::from_error(Box::new(tonic::TimeoutExpired(()))),
            tonic::Status::deadline_exceeded("provider control deadline elapsed"),
        ] {
            let error = ProviderProcessError::control("Health", ClientError::Transport(local));
            assert!(matches!(error, ProviderProcessError::RpcTimeout("Health")));
            let error = ApplicationError::from(error);
            assert_eq!(error.code, ApplicationErrorCode::ProviderUnavailable);
            assert!(error.retry().is_some_and(|retry| retry.retryable));
            assert!(!error.message.contains("Health"));
        }
        let cancelled = tonic::Status::cancelled("Timeout expired");
        assert!(matches!(
            ProviderProcessError::control("Health", ClientError::Transport(cancelled)),
            ProviderProcessError::Rpc(status) if status.code() == tonic::Code::Cancelled
        ));
    }
}
