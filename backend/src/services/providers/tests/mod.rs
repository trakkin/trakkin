mod artifacts;
#[cfg(feature = "embedded-database")]
pub(super) mod fixtures;
#[cfg(all(feature = "embedded-database", unix))]
mod history;
#[cfg(feature = "embedded-database")]
mod installation;
mod releases;
#[cfg(feature = "embedded-database")]
mod sources;
