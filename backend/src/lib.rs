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
    pub binary_assets: std::sync::Arc<dyn services::assets::BinaryAssetInteraction>,
    pub providers: models::providers::SharedProviderRegistry,
    pub mappings: std::sync::Arc<storage::mappings::MappingStore>,
}

pub(crate) fn random_uuid() -> Result<uuid::Uuid, getrandom::Error> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)?;
    Ok(uuid::Builder::from_random_bytes(bytes).into_uuid())
}
