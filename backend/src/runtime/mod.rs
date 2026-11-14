pub mod backup;
pub mod diagnostics;
mod entrypoint;
pub mod host;
pub mod key_rotation;
mod workers;

pub use entrypoint::run_from_environment;
