mod client;
mod codec;
mod credentials;
pub mod model;
mod provider;
mod server;
mod validation;

pub use tonic::async_trait;

pub use crate::common::{Failure, FailureRetryAdvice, FieldProblem};
pub use client::{Client, ClientError};
pub use credentials::{CredentialsUpdate, Session};
pub use provider::{ControlResult, ProviderControl};
pub use server::Service;
pub use validation::ValidationError;

use crate::wire::trakkin::{common::v1 as common_wire, control::v1 as wire};

pub const MAXIMUM_CONCURRENT_IMAGE_READS: usize = 4;
pub const MAXIMUM_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
pub(crate) const IMAGE_CONTENT_TYPES: [&str; 4] =
    ["image/jpeg", "image/png", "image/webp", "image/gif"];
pub(crate) const MAXIMUM_RESPONSE_BYTES: usize = MAXIMUM_IMAGE_BYTES as usize + 4 * 1024;
