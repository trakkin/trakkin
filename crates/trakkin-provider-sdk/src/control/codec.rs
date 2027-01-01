use std::time::Duration;

use prost::Message;

use super::{
    AuthenticationProgress, AuthenticationState, Failure, Health, ImageReference, ReadImageRequest,
    validation,
    wire::{self, AuthenticationStatus, HealthStatus, read_image_request::Image},
};
use crate::{
    codec::{Wire, decode_many, encode_many},
    common::{
        MAX_MESSAGE_BYTES, ValidationError, checked, require,
        time::{MAX_DURATION_SECONDS, nonnegative_duration},
    },
};

crate::codec::outcomes! {
    wire::{DescribeConnectionResponse, describe_connection_response}
        => wire::DescribeConnectionResult;
    wire::{ValidateConnectionResponse, validate_connection_response}
        => wire::ValidateConnectionResult;
    wire::{ListAuthenticationMethodsResponse, list_authentication_methods_response}
        => wire::ListAuthenticationMethodsResult;
    wire::{StartAuthenticationResponse, start_authentication_response}
        => wire::AuthenticationProgress;
    wire::{ContinueAuthenticationResponse, continue_authentication_response}
        => wire::AuthenticationProgress;
    wire::{CancelAuthenticationResponse, cancel_authentication_response} => ();
    wire::{OpenConnectionResponse, open_connection_response} => wire::OpenConnectionResult;
    wire::{DiscoverLibrariesResponse, discover_libraries_response}
        => wire::DiscoverLibrariesResult;
    wire::{ReadImageResponse, read_image_response} => wire::Image;
}

pub(super) fn check_message_size(message: &impl Message) -> Result<(), ValidationError> {
    require(
        message.encoded_len() <= MAX_MESSAGE_BYTES,
        "size of a control message",
    )
}

pub(super) fn decode_duration(
    value: &prost_types::Duration,
    name: &'static str,
) -> Result<Duration, ValidationError> {
    nonnegative_duration(value).ok_or(ValidationError::Invalid(name))
}

pub(super) fn encode_duration(
    value: Duration,
    name: &'static str,
) -> Result<prost_types::Duration, ValidationError> {
    if value.as_secs() > MAX_DURATION_SECONDS {
        return Err(ValidationError::Invalid(name));
    }
    Ok(prost_types::Duration {
        seconds: value.as_secs() as i64,
        nanos: value.subsec_nanos() as i32,
    })
}

pub(super) fn encode_health(health: Health) -> wire::HealthResponse {
    let (status, failure) = match health {
        Health::Ready => (HealthStatus::Ready, None),
        Health::Degraded(failure) => (HealthStatus::Degraded, Some(failure)),
        Health::NotReady(failure) => (HealthStatus::NotReady, Some(failure)),
    };
    wire::HealthResponse {
        status: status as i32,
        failure: failure.map(Wire::into_wire),
    }
}

pub(super) fn decode_health(response: wire::HealthResponse) -> Result<Health, ValidationError> {
    let Ok(status) = HealthStatus::try_from(response.status) else {
        return Ok(Health::NotReady(Failure::unsupported()));
    };
    let failure = response.failure.map(Failure::from_wire).transpose()?;
    match (status, failure) {
        (HealthStatus::Ready, None) => Ok(Health::Ready),
        (HealthStatus::Ready, Some(_)) => {
            Err(ValidationError::Unexpected("failure of a ready provider"))
        }
        (HealthStatus::Degraded, Some(failure)) => Ok(Health::Degraded(failure)),
        (HealthStatus::NotReady, Some(failure)) => Ok(Health::NotReady(failure)),
        (HealthStatus::Degraded | HealthStatus::NotReady, None) => {
            Err(ValidationError::Missing("reason a provider isn't ready"))
        }
        (HealthStatus::Unspecified, _) => Err(ValidationError::Invalid("health status")),
    }
}

pub(super) fn encode_authentication(
    progress: AuthenticationProgress,
    expected_id: Option<&str>,
) -> Result<wire::AuthenticationProgress, ValidationError> {
    let mut value = wire::AuthenticationProgress {
        authentication_id: progress.authentication_id,
        ..Default::default()
    };
    let encode_delay = |delay: Option<Duration>| {
        delay
            .map(|delay| encode_duration(delay, "retry delay of a sign-in"))
            .transpose()
    };
    value.status = match progress.state {
        AuthenticationState::Waiting {
            prompt,
            retry_after,
        } => {
            value.prompt = prompt.map(Wire::into_wire);
            value.retry_after = encode_delay(retry_after)?;
            AuthenticationStatus::Waiting
        }
        AuthenticationState::InputRequired {
            prompt,
            retry_after,
        } => {
            value.prompt = Some(prompt.into_wire());
            value.retry_after = encode_delay(retry_after)?;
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
    checked(value, |value| {
        validation::authentication_progress(value, expected_id)
    })
}

pub(super) fn decode_authentication(
    value: wire::AuthenticationProgress,
    expected_id: Option<&str>,
) -> Result<AuthenticationProgress, ValidationError> {
    validation::authentication_progress(&value, expected_id)?;
    let status = value.status();
    let prompt = value.prompt.map(Wire::from_wire).transpose()?;
    let retry_after = value
        .retry_after
        .as_ref()
        .map(|delay| decode_duration(delay, "retry delay of a sign-in"))
        .transpose()?;
    let state = match status {
        AuthenticationStatus::Waiting => AuthenticationState::Waiting {
            prompt,
            retry_after,
        },
        AuthenticationStatus::InputRequired => AuthenticationState::InputRequired {
            prompt: prompt.ok_or(ValidationError::Missing("sign-in prompt"))?,
            retry_after,
        },
        AuthenticationStatus::Completed => AuthenticationState::Completed {
            accounts: decode_many(value.accounts)?,
        },
        AuthenticationStatus::Cancelled => AuthenticationState::Cancelled,
        AuthenticationStatus::Expired => AuthenticationState::Expired,
        AuthenticationStatus::Unsupported => AuthenticationState::Unsupported,
        AuthenticationStatus::Unspecified => {
            return Err(ValidationError::Invalid("sign-in status"));
        }
    };
    Ok(AuthenticationProgress {
        authentication_id: value.authentication_id,
        state,
    })
}

pub(super) fn encode_image_request(
    request: ReadImageRequest,
) -> Result<wire::ReadImageRequest, ValidationError> {
    let image = match request.image {
        ImageReference::ConnectionIcon(key) => Image::ConnectionIcon(key),
        ImageReference::LibraryIcon { library, key } => Image::LibraryIcon(wire::LibraryIcon {
            library: Some(library),
            key,
        }),
        ImageReference::ItemArtwork { library, item, key } => {
            Image::ItemArtwork(wire::ItemArtwork {
                library: Some(library),
                item,
                key,
            })
        }
    };
    let request = wire::ReadImageRequest {
        image: Some(image),
        maximum_bytes: request.maximum_bytes,
    };
    checked(request, validation::image_request)
}

pub(super) fn decode_image_request(
    request: wire::ReadImageRequest,
) -> Result<ReadImageRequest, ValidationError> {
    validation::image_request(&request)?;
    let image = match request.image.expect("validated image") {
        Image::ConnectionIcon(key) => ImageReference::ConnectionIcon(key),
        Image::LibraryIcon(icon) => ImageReference::LibraryIcon {
            library: icon.library.expect("validated library key"),
            key: icon.key,
        },
        Image::ItemArtwork(artwork) => ImageReference::ItemArtwork {
            library: artwork.library.expect("validated library key"),
            item: artwork.item,
            key: artwork.key,
        },
    };
    Ok(ReadImageRequest {
        image,
        maximum_bytes: request.maximum_bytes,
    })
}
