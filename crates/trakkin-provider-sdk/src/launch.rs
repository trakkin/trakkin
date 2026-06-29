use serde::{Deserialize, Serialize};
use tonic::{
    Request, Status,
    metadata::{AsciiMetadataValue, MetadataValue},
    service::Interceptor,
};

const LAUNCH_TOKEN_HEADER: &str = "x-trakkin-launch-token";

#[derive(Deserialize, Serialize)]
pub struct Launch<S> {
    pub token: String,
    pub settings: S,
}

#[derive(Clone, Debug)]
pub struct LaunchToken(AsciiMetadataValue);

#[derive(Clone, Debug)]
pub struct LaunchTokenInterceptor {
    expected: AsciiMetadataValue,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("launch token must be non-empty ASCII metadata")]
pub struct InvalidLaunchToken;

impl LaunchToken {
    pub fn new(value: &str) -> Result<Self, InvalidLaunchToken> {
        if value.is_empty() {
            return Err(InvalidLaunchToken);
        }
        let mut value = MetadataValue::try_from(value).map_err(|_| InvalidLaunchToken)?;
        value.set_sensitive(true);
        Ok(Self(value))
    }

    pub fn apply<T>(&self, request: &mut Request<T>) {
        request
            .metadata_mut()
            .insert(LAUNCH_TOKEN_HEADER, self.0.clone());
    }

    pub fn interceptor(&self) -> LaunchTokenInterceptor {
        LaunchTokenInterceptor {
            expected: self.0.clone(),
        }
    }
}

impl Interceptor for LaunchTokenInterceptor {
    fn call(&mut self, request: Request<()>) -> Result<Request<()>, Status> {
        if request.metadata().get(LAUNCH_TOKEN_HEADER) == Some(&self.expected) {
            Ok(request)
        } else {
            Err(Status::unauthenticated("invalid launch token"))
        }
    }
}
