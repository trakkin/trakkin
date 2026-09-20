pub mod adapters;
pub mod error;
pub mod http;
pub mod mappings;
pub mod models;
pub mod runtime;
pub mod services;
pub mod storage;
#[cfg(test)]
pub(crate) mod testing;
pub mod workers;

#[derive(Clone)]
pub struct Application {
    pub public_url: trakkin_web::PublicUrl,
    pub sync: services::sync::SyncService,
    pub catalog: services::catalog::CatalogService,
    pub discovery: std::sync::Arc<storage::discovery::ConnectionDiscoveryStore>,
    pub connections: std::sync::Arc<services::connections::ConnectionService>,
    pub connection_coordinator: std::sync::Arc<
        services::connections::ConnectionCoordinator<adapters::provider::AdapterProcessLauncher>,
    >,
    pub providers: services::providers::Providers,
    pub mappings: std::sync::Arc<storage::mappings::MappingStore>,
}

pub(crate) fn random_uuid() -> Result<uuid::Uuid, getrandom::Error> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)?;
    Ok(uuid::Builder::from_random_bytes(bytes).into_uuid())
}
