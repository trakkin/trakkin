mod additions;
mod client;
mod codec;
mod credentials;
mod model;
mod provider;
mod service;
mod validation;

pub use client::Client;
pub use credentials::{
    Credentials, CredentialsError, CredentialsUpdate, Revision, Secrets, Session,
};
pub use model::*;
pub use provider::ControlProvider;
pub use service::Service;

use crate::wire::trakkin::control::v1 as wire;

pub const MAX_CONCURRENT_IMAGE_READS: usize = 4;
pub const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
pub(crate) const IMAGE_CONTENT_TYPES: [&str; 4] =
    ["image/jpeg", "image/png", "image/webp", "image/gif"];
pub(crate) const MAX_RESPONSE_BYTES: usize = MAX_IMAGE_BYTES as usize + 4 * 1024;
