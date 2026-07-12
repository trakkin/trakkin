use std::time::Duration;

use crate::wire::trakkin::common::v1::{self as wire, failure::Retry};

pub use wire::{FailureKind, FieldProblem};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureRetryAdvice {
    NotRetryable,
    Retryable,
    RetryAfter(Duration),
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct Failure {
    pub kind: FailureKind,
    pub code: String,
    pub message: String,
    pub retry: FailureRetryAdvice,
    pub field_problems: Vec<FieldProblem>,
}

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error(transparent)]
    Provider(#[from] Failure),
    #[error("{}", .0.message())]
    Transport(#[from] tonic::Status),
}

impl FailureKind {
    fn code(self) -> &'static str {
        match self {
            Self::Unspecified | Self::Internal => "internal",
            Self::Unsupported => "unsupported",
            Self::InvalidInput => "invalid_input",
            Self::Authentication => "authentication",
            Self::Permission => "permission_denied",
            Self::RateLimited => "rate_limited",
            Self::Unavailable => "unavailable",
            Self::Conflict => "conflict",
            Self::InvalidData => "invalid_data",
        }
    }
}

impl FailureRetryAdvice {
    pub fn is_retryable(self) -> bool {
        !matches!(self, Self::NotRetryable)
    }

    pub fn delay(self) -> Option<Duration> {
        match self {
            Self::RetryAfter(delay) => Some(delay),
            Self::NotRetryable | Self::Retryable => None,
        }
    }
}

impl Failure {
    pub fn new(kind: FailureKind, message: impl Into<String>) -> Self {
        Self::coded(kind, kind.code(), message)
    }

    pub fn coded(kind: FailureKind, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind,
            code: code.into(),
            message: message.into(),
            retry: if matches!(kind, FailureKind::RateLimited | FailureKind::Unavailable) {
                FailureRetryAdvice::Retryable
            } else {
                FailureRetryAdvice::NotRetryable
            },
            field_problems: Vec::new(),
        }
    }

    pub fn unsupported() -> Self {
        Self::new(FailureKind::Unsupported, "operation is not supported")
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(FailureKind::InvalidInput, message)
    }

    pub fn with_retry_after(mut self, delay: Duration) -> Self {
        self.retry = FailureRetryAdvice::RetryAfter(delay);
        self
    }

    pub fn with_field_problem(
        mut self,
        path: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        self.field_problems.push(FieldProblem {
            path: path.into(),
            code: code.into(),
            message: message.into(),
        });
        self
    }
}

impl From<Failure> for wire::Failure {
    fn from(failure: Failure) -> Self {
        let retry = match failure.retry {
            FailureRetryAdvice::NotRetryable => Retry::NotRetryable(()),
            FailureRetryAdvice::Retryable => Retry::Retryable(()),
            FailureRetryAdvice::RetryAfter(delay) => Retry::RetryAfter(
                prost_types::Duration::try_from(delay).unwrap_or(prost_types::Duration {
                    seconds: i64::MAX,
                    nanos: 0,
                }),
            ),
        };
        Self {
            kind: failure.kind.into(),
            code: failure.code,
            message: failure.message,
            retry: Some(retry),
            field_problems: failure.field_problems,
        }
    }
}

impl TryFrom<wire::Failure> for Failure {
    type Error = Failure;

    fn try_from(failure: wire::Failure) -> Result<Self, Failure> {
        // A newer provider may know kinds that this version does not.
        let kind = FailureKind::try_from(failure.kind).unwrap_or(FailureKind::Unsupported);
        let retry = match failure.retry {
            Some(Retry::NotRetryable(())) => FailureRetryAdvice::NotRetryable,
            Some(Retry::Retryable(())) => FailureRetryAdvice::Retryable,
            Some(Retry::RetryAfter(delay)) => Duration::try_from(delay)
                .map(FailureRetryAdvice::RetryAfter)
                .map_err(|_| malformed("the retry delay is negative"))?,
            None => return Err(malformed("there is no retry advice")),
        };
        if kind == FailureKind::Unspecified || failure.message.is_empty() {
            return Err(malformed("the kind and the message are required"));
        }
        Ok(Self {
            kind,
            code: failure.code,
            message: failure.message,
            retry,
            field_problems: failure.field_problems,
        })
    }
}

fn malformed(reason: &str) -> Failure {
    Failure::new(
        FailureKind::InvalidData,
        format!("the provider returned an invalid failure: {reason}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_survives_the_wire_with_its_retry_advice() {
        for retry in [
            FailureRetryAdvice::NotRetryable,
            FailureRetryAdvice::Retryable,
            FailureRetryAdvice::RetryAfter(Duration::from_millis(1250)),
        ] {
            let failure = Failure {
                retry,
                ..Failure::new(FailureKind::RateLimited, "try again later").with_field_problem(
                    "access_token",
                    "limited",
                    "this token is rate limited",
                )
            };
            let wire = wire::Failure::from(failure.clone());
            assert_eq!(Failure::try_from(wire).unwrap(), failure);
        }
    }

    #[test]
    fn a_malformed_failure_is_still_a_failure() {
        let valid = wire::Failure::from(Failure::new(FailureKind::Internal, "broken"));
        for failure in [
            wire::Failure {
                retry: None,
                ..valid.clone()
            },
            wire::Failure {
                kind: 0,
                ..valid.clone()
            },
            wire::Failure {
                retry: Some(Retry::RetryAfter(prost_types::Duration {
                    seconds: -1,
                    nanos: 0,
                })),
                ..valid.clone()
            },
        ] {
            let error = Failure::try_from(failure).unwrap_err();
            assert_eq!(error.kind, FailureKind::InvalidData);
        }
        let newer = wire::Failure { kind: 99, ..valid };
        let failure = Failure::try_from(newer).unwrap();
        assert_eq!(failure.kind, FailureKind::Unsupported);
    }
}
