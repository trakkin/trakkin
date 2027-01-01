pub mod bootstrap;
mod client;
mod codec;
pub mod common;
pub mod control;
#[cfg(feature = "http")]
pub mod http;
pub mod library;
pub mod runtime;
#[cfg(feature = "testing")]
pub mod testing;
pub mod wire;

pub use prost_types::{Duration, Timestamp};
pub use semver::Version;
pub use tonic::async_trait;
pub use trakkin_identifiers::{Namespace, NativeRef};

pub use bootstrap::{
    BOOTSTRAP_VERSION, LaunchMessageError, LaunchRequest, MAX_BOOTSTRAP_MESSAGE_BYTES,
    ReadyMessage, parse_ready_message, read_launch_request, write_ready_message,
};
pub use client::ClientError;
#[cfg(feature = "process")]
pub use runtime::run_provider;
pub use runtime::{
    InvalidLaunchToken, LAUNCH_TOKEN_HEADER, LaunchToken, LaunchTokenInterceptor, ServeError,
    serve_provider,
};
pub use wire::FILE_DESCRIPTOR_SET;

pub const PROTOCOL_VERSION: Version = Version::new(1, 0, 0);
