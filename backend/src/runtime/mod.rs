pub mod backup;
pub mod diagnostics;
mod entrypoint;
pub mod host;
mod workers;

pub use entrypoint::run_from_environment;
