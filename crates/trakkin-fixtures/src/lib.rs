#[cfg(feature = "services")]
pub mod git;
mod openapi;

pub use openapi::assert_openapi;
