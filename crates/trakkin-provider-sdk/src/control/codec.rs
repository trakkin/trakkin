use prost::Message;

use super::{ControlResult, Failure, common_wire, validation::ValidationError, wire};
use crate::codec::Wire;

pub(super) const MAXIMUM_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

pub(super) trait Outcome: Message {
    type Payload;

    fn pack(result: Result<Self::Payload, common_wire::Failure>) -> Self;

    fn unpack(self) -> Result<Result<Self::Payload, common_wire::Failure>, ValidationError>;
}

pub(super) fn check_message_size(
    message: &impl Message,
    maximum: usize,
) -> Result<(), ValidationError> {
    if message.encoded_len() > maximum {
        Err(ValidationError::Invalid("control message byte budget"))
    } else {
        Ok(())
    }
}

pub(super) fn decode<M: Wire>(value: M::Proto) -> Result<M, ValidationError> {
    M::from_wire(value).map_err(|_| ValidationError::Invalid("control model"))
}

pub(super) fn decode_many<M: Wire>(values: Vec<M::Proto>) -> Result<Vec<M>, ValidationError> {
    values.into_iter().map(decode).collect()
}

pub(super) fn encode_many<M: Wire>(values: Vec<M>) -> Vec<M::Proto> {
    values.into_iter().map(Wire::into_wire).collect()
}

macro_rules! outcomes {
    ($($response:ident, $module:ident => $payload:ty;)*) => {$(
        impl Outcome for wire::$response {
            type Payload = $payload;

            fn pack(result: Result<Self::Payload, common_wire::Failure>) -> Self {
                use wire::$module::Outcome;
                Self { outcome: Some(match result {
                    Ok(value) => Outcome::Result(value),
                    Err(error) => Outcome::Failure(error),
                }) }
            }

            fn unpack(self) -> Result<Result<Self::Payload, common_wire::Failure>, ValidationError> {
                use wire::$module::Outcome;
                match self.outcome {
                    Some(Outcome::Result(value)) => Ok(Ok(value)),
                    Some(Outcome::Failure(error)) => Ok(Err(error)),
                    None => Err(ValidationError::Missing("control outcome")),
                }
            }
        }
    )*};
}

outcomes! {
    DescribeConnectionResponse, describe_connection_response => wire::DescribeConnectionResult;
    ValidateConnectionResponse, validate_connection_response => wire::ValidateConnectionResult;
    OpenConnectionResponse, open_connection_response => wire::OpenConnectionResult;
    DiscoverSourcesResponse, discover_sources_response => wire::DiscoverSourcesResult;
}

pub(super) fn encode_outcome<R: Outcome, T>(
    value: ControlResult<T>,
    encode: impl FnOnce(T) -> Result<R::Payload, ValidationError>,
) -> Result<R, ValidationError> {
    Ok(R::pack(match value {
        Ok(value) => Ok(encode(value)?),
        Err(failure) => Err(encode_failure(failure)?),
    }))
}

pub(super) fn decode_outcome<R: Outcome, T>(
    value: R,
    decode: impl FnOnce(R::Payload) -> Result<T, ValidationError>,
) -> Result<ControlResult<T>, ValidationError> {
    Ok(match value.unpack()? {
        Ok(value) => Ok(decode(value)?),
        Err(failure) => Err(decode_failure(failure)?),
    })
}

fn encode_failure(failure: Failure) -> Result<common_wire::Failure, ValidationError> {
    failure
        .validate()
        .map_err(|_| ValidationError::Invalid("operation failure"))?;
    Ok(failure.into_wire())
}

fn decode_failure(failure: common_wire::Failure) -> Result<Failure, ValidationError> {
    Failure::from_wire(failure).map_err(|_| ValidationError::Invalid("operation failure"))
}

pub(super) fn checked<T>(
    value: T,
    validate: impl FnOnce(&T) -> Result<(), ValidationError>,
) -> Result<T, ValidationError> {
    validate(&value)?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::common::{FailureKind, FieldProblem};

    #[test]
    fn control_outcome_keeps_the_shared_failure_metadata() {
        let mut failure = Failure::coded(
            FailureKind::InvalidInput,
            "invalid_library",
            "Invalid library",
        )
        .with_retry_after(Duration::new(1, 234));
        failure.field_problems.push(FieldProblem {
            path: "library".into(),
            code: "missing".into(),
            message: "A library is required".into(),
        });
        let response = encode_outcome::<wire::DescribeConnectionResponse, ()>(
            Err(failure.clone()),
            |_| unreachable!(),
        )
        .unwrap();
        let response =
            wire::DescribeConnectionResponse::decode(response.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decode_outcome(response, |_| Ok(())).unwrap(), Err(failure));
    }
}
