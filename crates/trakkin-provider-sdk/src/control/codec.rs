use std::time::Duration;

use prost::Message;

use super::{
    ControlResult, Failure, common_wire,
    model::{self, AssetOwner, AuthenticationState, Health},
    validation::{self, ValidationError},
    wire::{self, AuthenticationStatus, HealthStatus},
};
use crate::{codec::Wire, common::time};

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
    ListAuthenticationMethodsResponse, list_authentication_methods_response => wire::ListAuthenticationMethodsResult;
    StartAuthenticationResponse, start_authentication_response => wire::AuthenticationProgress;
    ContinueAuthenticationResponse, continue_authentication_response => wire::AuthenticationProgress;
    CancelAuthenticationResponse, cancel_authentication_response => ();
    OpenConnectionResponse, open_connection_response => wire::OpenConnectionResult;
    DiscoverSourcesResponse, discover_sources_response => wire::DiscoverSourcesResult;
    ReadAssetResponse, read_asset_response => wire::ReadAssetResult;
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

pub(super) fn decode_duration(
    value: &prost_types::Duration,
    field: &'static str,
) -> Result<Duration, ValidationError> {
    time::nonnegative_duration(value).ok_or(ValidationError::Invalid(field))
}

pub(super) fn encode_duration(
    value: Duration,
    field: &'static str,
) -> Result<prost_types::Duration, ValidationError> {
    if value.as_secs() > time::MAX_DURATION_SECONDS {
        return Err(ValidationError::Invalid(field));
    }
    Ok(prost_types::Duration {
        seconds: value.as_secs() as i64,
        nanos: value.subsec_nanos() as i32,
    })
}

pub(super) fn encode_health(value: Health) -> Result<wire::HealthResponse, ValidationError> {
    let (status, error) = match value {
        Health::Ready => (HealthStatus::Ready, None),
        Health::Degraded(failure) => (HealthStatus::Degraded, Some(encode_failure(failure)?)),
        Health::NotReady(failure) => (HealthStatus::NotReady, Some(encode_failure(failure)?)),
    };
    Ok(wire::HealthResponse {
        status: status as i32,
        failure: error,
    })
}

pub(super) fn decode_health(value: wire::HealthResponse) -> Result<Health, ValidationError> {
    let Ok(status) = HealthStatus::try_from(value.status) else {
        return Ok(Health::NotReady(Failure::unsupported()));
    };
    match (status, value.failure) {
        (HealthStatus::Ready, None) => Ok(Health::Ready),
        (HealthStatus::Ready, Some(_)) => Err(ValidationError::ErrorWithPayload),
        (HealthStatus::Degraded, Some(failure)) => Ok(Health::Degraded(decode_failure(failure)?)),
        (HealthStatus::NotReady, Some(failure)) => Ok(Health::NotReady(decode_failure(failure)?)),
        (HealthStatus::Degraded | HealthStatus::NotReady, None) => {
            Err(ValidationError::Missing("health error"))
        }
        (HealthStatus::Unspecified, _) => Err(ValidationError::Invalid("health status")),
    }
}

pub(super) fn start_authentication_request(
    value: &wire::StartAuthenticationRequest,
) -> Result<(), ValidationError> {
    validation::non_empty_text(&value.method, "authentication method")?;
    validation::configuration_values(&value.values)
}

pub(super) fn continue_authentication_request(
    value: &wire::ContinueAuthenticationRequest,
) -> Result<(), ValidationError> {
    validation::non_empty_text(&value.authentication_id, "authentication ID")?;
    validation::configuration_values(&value.values)
}

pub(super) fn encode_authentication(
    progress: model::AuthenticationProgress,
    expected_id: Option<&str>,
) -> Result<wire::AuthenticationProgress, ValidationError> {
    let mut value = wire::AuthenticationProgress {
        authentication_id: progress.authentication_id,
        ..Default::default()
    };
    value.status = match progress.state {
        AuthenticationState::Waiting {
            prompt,
            retry_after,
        } => {
            value.prompt = prompt.map(Wire::into_wire);
            value.retry_after = retry_after
                .map(|delay| encode_duration(delay, "authentication retry delay"))
                .transpose()?;
            AuthenticationStatus::Waiting
        }
        AuthenticationState::InputRequired {
            prompt,
            retry_after,
        } => {
            value.prompt = Some(prompt.into_wire());
            value.retry_after = retry_after
                .map(|delay| encode_duration(delay, "authentication retry delay"))
                .transpose()?;
            AuthenticationStatus::InputRequired
        }
        AuthenticationState::Completed { accounts } => {
            value.accounts = encode_many(accounts);
            AuthenticationStatus::Completed
        }
        AuthenticationState::Cancelled => AuthenticationStatus::Cancelled,
        AuthenticationState::Expired => AuthenticationStatus::Expired,
        AuthenticationState::Unsupported => AuthenticationStatus::Unsupported,
    } as i32;
    checked(value, |value| validate_authentication(value, expected_id))
}

pub(super) fn known_fields(fields: &[wire::ConfigurationField]) -> bool {
    fields
        .iter()
        .all(|field| wire::ConfigurationValueKind::try_from(field.value_kind).is_ok())
}

pub(super) fn decode_authentication(
    value: wire::AuthenticationProgress,
    expected_id: Option<&str>,
) -> Result<model::AuthenticationProgress, ValidationError> {
    let mut value = value;
    if AuthenticationStatus::try_from(value.status).is_err()
        || value
            .prompt
            .as_ref()
            .is_some_and(|prompt| !known_fields(&prompt.fields))
    {
        value = wire::AuthenticationProgress {
            authentication_id: value.authentication_id,
            status: AuthenticationStatus::Unsupported as i32,
            ..Default::default()
        };
    }
    validate_authentication(&value, expected_id)?;
    let retry_after = value
        .retry_after
        .as_ref()
        .map(|delay| decode_duration(delay, "authentication retry delay"))
        .transpose()?;
    let state = match value.status() {
        AuthenticationStatus::Waiting => AuthenticationState::Waiting {
            prompt: value.prompt.map(decode).transpose()?,
            retry_after,
        },
        AuthenticationStatus::InputRequired => AuthenticationState::InputRequired {
            prompt: decode(
                value
                    .prompt
                    .ok_or(ValidationError::Missing("authentication prompt"))?,
            )?,
            retry_after,
        },
        AuthenticationStatus::Completed => AuthenticationState::Completed {
            accounts: decode_many(value.accounts)?,
        },
        AuthenticationStatus::Cancelled => AuthenticationState::Cancelled,
        AuthenticationStatus::Expired => AuthenticationState::Expired,
        AuthenticationStatus::Unsupported => AuthenticationState::Unsupported,
        AuthenticationStatus::Unspecified => {
            return Err(ValidationError::Invalid("authentication status"));
        }
    };
    Ok(model::AuthenticationProgress {
        authentication_id: value.authentication_id,
        state,
    })
}

fn validate_authentication(
    value: &wire::AuthenticationProgress,
    expected_id: Option<&str>,
) -> Result<(), ValidationError> {
    validation::authentication_progress(value)?;
    if expected_id.is_some_and(|id| id != value.authentication_id) {
        return Err(ValidationError::Invalid("authentication ID mismatch"));
    }
    Ok(())
}

pub(super) fn encode_asset_request(
    value: model::ReadAssetRequest,
) -> Result<wire::ReadAssetRequest, ValidationError> {
    let (source_key, entity_key) = match value.owner {
        AssetOwner::Connection => (None, None),
        AssetOwner::Source(source) => (Some(source), None),
        AssetOwner::Item { source, entity } => (Some(source), Some(entity)),
    };
    checked(
        wire::ReadAssetRequest {
            source_key,
            entity_key,
            asset_key: Some(value.asset_key),
            maximum_bytes: value.maximum_bytes,
        },
        validation::asset_request,
    )
}

pub(super) fn decode_asset_request(
    value: wire::ReadAssetRequest,
) -> Result<model::ReadAssetRequest, ValidationError> {
    validation::asset_request(&value)?;
    let owner = match (value.source_key, value.entity_key) {
        (None, None) => AssetOwner::Connection,
        (Some(source), None) => AssetOwner::Source(source),
        (Some(source), Some(entity)) => AssetOwner::Item { source, entity },
        (None, Some(_)) => return Err(ValidationError::Invalid("item artwork requires a source")),
    };
    Ok(model::ReadAssetRequest {
        owner,
        asset_key: value
            .asset_key
            .ok_or(ValidationError::Missing("asset key"))?,
        maximum_bytes: value.maximum_bytes,
    })
}

pub(super) fn encode_asset(
    value: model::ReadAssetResult,
    maximum_bytes: u64,
) -> Result<wire::ReadAssetResult, ValidationError> {
    validation::asset_content(
        &value.content,
        &value.content_type,
        &value.cache_control,
        maximum_bytes,
    )?;
    let hash = wire::ContentHash {
        algorithm: Some(wire::Term {
            namespace: "trakkin".into(),
            name: "sha256".into(),
        }),
        digest: value.sha256_digest().to_vec(),
    };
    Ok(wire::ReadAssetResult {
        full_length: value.content.len() as u64,
        content: value.content,
        content_type: value.content_type,
        cache_control: value.cache_control,
        hash: Some(hash),
    })
}

pub(super) fn decode_asset(
    value: wire::ReadAssetResult,
    maximum_bytes: u64,
    allowed_content_types: &[String],
) -> Result<model::ReadAssetResult, ValidationError> {
    validation::asset_result(&value, maximum_bytes, allowed_content_types)?;
    Ok(model::ReadAssetResult {
        content: value.content,
        content_type: value.content_type,
        cache_control: value.cache_control,
    })
}

#[cfg(test)]
mod tests {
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
