use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::time;
use crate::{
    codec::Wire,
    wire::trakkin::common::v1::{self as wire, failure::Retry},
};

crate::codec::protocol_enum! {
    wire::FailureKind;

    #[derive(serde::Deserialize, serde::Serialize)]
    #[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
    #[serde(rename_all = "snake_case")]
    pub enum FailureKind {
        Unsupported,
        InvalidInput,
        Authentication,
        Permission,
        RateLimited,
        Unavailable,
        Conflict,
        InvalidData,
        Internal,
    }
}

crate::codec::model! {
    wire::FieldProblem;

    #[derive(serde::Deserialize, serde::Serialize)]
    #[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct FieldProblem {
        pub path: String => same,
        pub code: String => same,
        pub message: String => same,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FailureRetryAdvice {
    NotRetryable,
    Retryable,
    RetryAfter { seconds: u64, nanoseconds: u32 },
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, thiserror::Error)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[error("{message}")]
pub struct Failure {
    pub kind: FailureKind,
    pub code: String,
    pub message: String,
    pub retry: FailureRetryAdvice,
    pub field_problems: Vec<FieldProblem>,
}

impl FailureKind {
    fn code(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported",
            Self::InvalidInput => "invalid_input",
            Self::Authentication => "authentication",
            Self::Permission => "permission_denied",
            Self::RateLimited => "rate_limited",
            Self::Unavailable => "unavailable",
            Self::Conflict => "conflict",
            Self::InvalidData => "invalid_data",
            Self::Internal => "internal",
        }
    }
}

impl FailureRetryAdvice {
    pub fn retry_after(delay: Duration) -> Self {
        if delay.is_zero() {
            Self::Retryable
        } else {
            Self::RetryAfter {
                seconds: delay.as_secs(),
                nanoseconds: delay.subsec_nanos(),
            }
        }
    }

    pub fn is_retryable(self) -> bool {
        !matches!(self, Self::NotRetryable)
    }

    pub fn delay(self) -> Option<Duration> {
        match self {
            Self::RetryAfter {
                seconds,
                nanoseconds,
            } if seconds <= time::MAX_DURATION_SECONDS && nanoseconds < 1_000_000_000 => {
                let delay = Duration::new(seconds, nanoseconds);
                (!delay.is_zero()).then_some(delay)
            }
            _ => None,
        }
    }
}

impl Failure {
    pub fn validate(&self) -> Result<(), Failure> {
        if !valid_text(&self.code) || !valid_text(&self.message) || self.message.len() > 2048 {
            return Err(Self::invalid("invalid provider failure code or message"));
        }
        if matches!(self.retry, FailureRetryAdvice::RetryAfter { .. })
            && self.retry.delay().is_none()
        {
            return Err(Self::invalid("invalid provider retry delay"));
        }
        if self.field_problems.len() > 64 {
            return Err(Self::invalid("too many provider field problems"));
        }
        for problem in &self.field_problems {
            validate_field_problem(&problem.path, &problem.code, &problem.message)?;
        }
        Ok(())
    }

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

    pub fn with_retry_after(mut self, delay: Duration) -> Self {
        self.retry = FailureRetryAdvice::retry_after(delay);
        self
    }

    pub fn retry_after_milliseconds(&self) -> Option<u64> {
        self.retry
            .delay()
            .map(|delay| delay.as_nanos().div_ceil(1_000_000) as u64)
    }

    pub fn unsupported() -> Self {
        Self::new(FailureKind::Unsupported, "operation is not supported")
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(FailureKind::InvalidInput, message)
    }
}

impl TryFrom<wire::Failure> for Failure {
    type Error = Failure;
    fn try_from(value: wire::Failure) -> Result<Self, Failure> {
        Self::from_wire(value)
    }
}

impl Wire for Failure {
    type Proto = wire::Failure;

    fn into_wire(self) -> Self::Proto {
        let retry = match self.retry {
            FailureRetryAdvice::NotRetryable => Retry::NotRetryable(()),
            FailureRetryAdvice::Retryable => Retry::Retryable(()),
            FailureRetryAdvice::RetryAfter {
                seconds,
                nanoseconds,
            } => Retry::RetryAfter(prost_types::Duration {
                seconds: seconds.try_into().unwrap_or(i64::MAX),
                nanos: nanoseconds.try_into().unwrap_or(i32::MAX),
            }),
        };
        Self::Proto {
            kind: self.kind.into_wire(),
            code: self.code,
            message: self.message,
            retry: Some(retry),
            field_problems: self
                .field_problems
                .into_iter()
                .map(Wire::into_wire)
                .collect(),
        }
    }

    fn from_wire(value: Self::Proto) -> Result<Self, Failure> {
        let retry = match value.retry.ok_or_else(crate::codec::missing)? {
            Retry::NotRetryable(()) => FailureRetryAdvice::NotRetryable,
            Retry::Retryable(()) => FailureRetryAdvice::Retryable,
            Retry::RetryAfter(delay) => {
                let delay = time::nonnegative_duration(&delay)
                    .filter(|delay| !delay.is_zero())
                    .ok_or_else(|| Self::invalid("invalid provider retry delay"))?;
                FailureRetryAdvice::retry_after(delay)
            }
        };
        let failure = Self {
            kind: if wire::FailureKind::try_from(value.kind).is_err() {
                FailureKind::Unsupported
            } else {
                FailureKind::from_wire(value.kind)?
            },
            code: value.code,
            message: value.message,
            retry,
            field_problems: crate::codec::collect(value.field_problems)?,
        };
        failure.validate()?;
        Ok(failure)
    }
}

fn valid_text(value: &str) -> bool {
    !value.is_empty() && !value.chars().any(char::is_control)
}

pub(crate) fn validate_field_problem(path: &str, code: &str, message: &str) -> Result<(), Failure> {
    if !valid_text(path) || !valid_text(code) || !valid_text(message) {
        return Err(Failure::invalid("invalid provider field problem"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use prost::Message;

    use super::*;

    fn failure() -> Failure {
        let mut failure =
            Failure::coded(FailureKind::RateLimited, "native_limit", "Try again later");
        failure.field_problems.push(FieldProblem {
            path: "account".into(),
            code: "account_limit".into(),
            message: "This account is rate limited".into(),
        });
        failure
    }

    #[test]
    fn shared_failure_roundtrips_metadata_and_exact_retry_advice() {
        for retry in [
            FailureRetryAdvice::NotRetryable,
            FailureRetryAdvice::Retryable,
            FailureRetryAdvice::retry_after(Duration::new(1, 234)),
        ] {
            let expected = Failure { retry, ..failure() };
            let encoded = expected.clone().into_wire().encode_to_vec();
            let decoded =
                Failure::from_wire(wire::Failure::decode(encoded.as_slice()).unwrap()).unwrap();
            assert_eq!(decoded, expected);
            if retry.delay().is_some() {
                assert_eq!(decoded.retry_after_milliseconds(), Some(1001));
            }
        }
    }

    #[test]
    fn shared_failure_rejects_malformed_metadata_and_retry_advice() {
        let valid = failure().into_wire();
        for retry in [
            None,
            Some(Retry::RetryAfter(prost_types::Duration::default())),
            Some(Retry::RetryAfter(prost_types::Duration {
                seconds: -1,
                nanos: 0,
            })),
            Some(Retry::RetryAfter(prost_types::Duration {
                seconds: 1,
                nanos: 1_000_000_000,
            })),
            Some(Retry::RetryAfter(prost_types::Duration {
                seconds: time::MAX_DURATION_SECONDS as i64 + 1,
                nanos: 0,
            })),
        ] {
            assert!(
                Failure::from_wire(wire::Failure {
                    retry,
                    ..valid.clone()
                })
                .is_err()
            );
        }
        assert!(
            Failure::from_wire(wire::Failure {
                kind: 0,
                ..valid.clone()
            })
            .is_err()
        );
        assert_eq!(
            Failure::from_wire(wire::Failure {
                kind: i32::MAX,
                ..valid.clone()
            })
            .unwrap()
            .kind,
            FailureKind::Unsupported
        );
        assert!(
            Failure::from_wire(wire::Failure {
                code: String::new(),
                ..valid.clone()
            })
            .is_err()
        );
        assert!(
            Failure::from_wire(wire::Failure {
                field_problems: vec![wire::FieldProblem::default()],
                ..valid
            })
            .is_err()
        );
        assert!(
            failure()
                .with_retry_after(Duration::MAX)
                .validate()
                .is_err()
        );
    }
}
