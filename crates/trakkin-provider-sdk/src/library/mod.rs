mod additions;
mod client;
mod codec;
mod model;
mod provider;
mod rating;
mod service;
mod validation;

pub use crate::{
    common::{Context, Failure, FailureKind, Key, Result},
    wire::trakkin::library::v1::*,
};
pub use client::Client;
pub use provider::{LibraryProvider, SignalStream};
pub use rating::canonical_rating;
pub use service::{Service, remaining_budget, require_budget};

pub const MAX_CALLBACK_BODY_BYTES: usize = 3 * 1024 * 1024;
pub const MAX_PAGE_SIZE: u32 = 500;
