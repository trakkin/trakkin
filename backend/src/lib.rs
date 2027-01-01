// Lets unit tests share helpers with the integration tests.
#[cfg(test)]
extern crate self as trakkin;

pub mod adapters;
pub mod error;
pub mod http;
pub mod models;
pub mod runtime;
pub mod services;
pub mod storage;
#[cfg(test)]
pub(crate) mod testing;
pub mod workers;

#[derive(Clone)]
pub struct Application {
    pub activity: storage::activity::ActivityStore,
    pub auth: std::sync::Arc<services::auth::AuthService>,
    pub instance: services::instance::InstanceService,
    pub notifications: services::notifications::InAppNotifier,
    pub operations: services::operations::OperationsService,
    pub sync: services::sync::SyncService,
    pub catalog: services::catalog::CatalogService,
    pub discovery: std::sync::Arc<storage::discovery::ConnectionDiscoveryStore>,
    pub connections: std::sync::Arc<services::connections::ConnectionService>,
    pub connection_interaction: std::sync::Arc<dyn services::connections::ConnectionInteraction>,
    pub images: std::sync::Arc<dyn services::images::ImageInteraction>,
    pub providers: models::providers::SharedProviderRegistry,
    pub mappings: std::sync::Arc<storage::mappings::MappingStore>,
    /// Turns true when the host stops, so that open streams can end.
    pub shutdown: tokio::sync::watch::Receiver<bool>,
}

pub(crate) fn random_uuid() -> Result<uuid::Uuid, getrandom::Error> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)?;
    Ok(uuid::Builder::from_random_bytes(bytes).into_uuid())
}
