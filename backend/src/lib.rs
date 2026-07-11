mod adapters;
pub mod error;
mod files;
pub mod http;
pub mod mappings;
pub mod models;
pub mod services;
pub mod storage;
pub mod workers;

pub struct Application {
    catalog: services::catalog::CatalogService,
    connections: std::sync::Arc<services::connections::ConnectionService>,
    data_directory: std::path::PathBuf,
    database: storage::database::DatabaseRuntime,
    scanner: tokio::task::JoinHandle<()>,
    stop: tokio::sync::watch::Sender<bool>,
}

impl Application {
    pub async fn start(
        data_directory: std::path::PathBuf,
        provider_directory: std::path::PathBuf,
    ) -> Result<Self, error::Error> {
        let database = storage::database::DatabaseRuntime::start(&data_directory).await?;
        let master_key = files::load_or_create_secret(&data_directory.join("master.key"))
            .map_err(storage::database::DatabaseError::from)?;
        let connections = std::sync::Arc::new(services::connections::ConnectionService::new(
            storage::connections::PostgresConnectionRepository::new(
                database.pool(),
                storage::connections::ConnectionMasterKey::new(master_key),
            ),
            services::providers::Providers::new(provider_directory),
        ));
        let catalog = services::catalog::CatalogService::new(
            storage::catalog::CatalogStore::new(database.pool()),
            connections.clone(),
        );
        catalog.store.recover().await?;

        let stop = tokio::sync::watch::Sender::new(false);
        let scanner = tokio::spawn({
            let catalog = catalog.clone();
            let shutdown = stop.subscribe();
            async move {
                workers::runner::run_worker("catalog", shutdown, || catalog.scan_next()).await;
            }
        });
        Ok(Self {
            catalog,
            connections,
            data_directory,
            database,
            scanner,
            stop,
        })
    }

    pub async fn shutdown(self) -> Result<(), storage::database::DatabaseError> {
        self.stop.send_replace(true);
        let _ = self.scanner.await;
        self.database.shutdown().await
    }
}
