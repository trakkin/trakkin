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
    database: storage::database::DatabaseRuntime,
    mappings: services::mappings::MappingService,
    stop: tokio::sync::watch::Sender<bool>,
    sync: services::sync::SyncService,
    workers: [tokio::task::JoinHandle<()>; 3],
}

pub struct Configuration {
    pub data_directory: std::path::PathBuf,
    pub database_url: Option<String>,
    pub provider_directory: std::path::PathBuf,
}

impl Application {
    pub async fn start(configuration: Configuration) -> Result<Self, error::Error> {
        let Configuration {
            data_directory,
            database_url,
            provider_directory,
        } = configuration;
        let database = match database_url {
            Some(url) => storage::database::DatabaseRuntime::connect(&url).await?,
            None => storage::database::DatabaseRuntime::start(&data_directory).await?,
        };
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
        let mappings = services::mappings::MappingService::new(
            storage::mappings::MappingStore::new(database.pool()),
            data_directory,
        );
        let sync = services::sync::SyncService::new(
            storage::policies::PolicyStore::new(database.pool()),
            storage::sync::SyncStore::new(database.pool()),
            catalog.store.clone(),
            connections.clone(),
            mappings.clone(),
        );
        sync.store.recover().await?;

        let stop = tokio::sync::watch::Sender::new(false);
        let workers = [
            tokio::spawn({
                let catalog = catalog.clone();
                let shutdown = stop.subscribe();
                async move {
                    workers::runner::run_worker("catalog", &catalog.wake, shutdown, || {
                        catalog.scan_next()
                    })
                    .await;
                }
            }),
            tokio::spawn({
                let mappings = mappings.clone();
                let shutdown = stop.subscribe();
                async move {
                    workers::runner::run_worker("mappings", &mappings.wake, shutdown, || {
                        mappings.check_next()
                    })
                    .await;
                }
            }),
            tokio::spawn({
                let sync = sync.clone();
                let shutdown = stop.subscribe();
                async move {
                    workers::runner::run_worker("synchronization", &sync.wake, shutdown, || {
                        sync.work()
                    })
                    .await;
                }
            }),
        ];
        Ok(Self {
            catalog,
            connections,
            database,
            mappings,
            stop,
            sync,
            workers,
        })
    }

    pub async fn shutdown(self) -> Result<(), storage::database::DatabaseError> {
        self.stop.send_replace(true);
        for worker in self.workers {
            let _ = worker.await;
        }
        self.database.shutdown().await
    }
}
