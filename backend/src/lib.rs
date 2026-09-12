pub mod adapters;
pub mod error;
mod files;
pub mod http;
pub mod mappings;
pub mod models;
pub mod services;
pub mod storage;
pub mod workers;

const DISCOVERY_WORKERS: usize = 2;

pub struct Application {
    pub sync: services::sync::SyncService,
    pub catalog: services::catalog::CatalogService,
    pub discovery: std::sync::Arc<storage::discovery::ConnectionDiscoveryStore>,
    pub connections: std::sync::Arc<services::connections::ConnectionService>,
    pub connection_coordinator: std::sync::Arc<
        services::connections::ConnectionCoordinator<adapters::provider::AdapterProcessLauncher>,
    >,
    pub providers: services::providers::Providers,
    pub mappings: services::mappings::MappingService,
    database: storage::database::DatabaseRuntime,
    sessions: adapters::sessions::ProcessSessionRegistry<adapters::provider::AdapterProcess>,
    stop: tokio::sync::watch::Sender<bool>,
    workers: Vec<tokio::task::JoinHandle<()>>,
}

pub struct Configuration {
    pub data_directory: std::path::PathBuf,
    pub database_url: Option<String>,
    pub provider_directory: std::path::PathBuf,
}

impl Application {
    pub async fn start(configuration: Configuration) -> Result<Self, Box<dyn std::error::Error>> {
        let Configuration {
            data_directory,
            database_url,
            provider_directory,
        } = configuration;
        let database = match database_url {
            Some(url) => storage::database::DatabaseRuntime::connect(&url).await?,
            None => storage::database::DatabaseRuntime::start(&data_directory).await?,
        };
        std::fs::create_dir_all(&data_directory)?;
        let master_key = files::load_or_create_secret(&data_directory.join("master.key"))?;
        let providers = services::providers::Providers::new(provider_directory);
        let connection_repository = storage::connections::PostgresConnectionRepository::new(
            database.pool(),
            storage::connections::ConnectionMasterKey::new(master_key),
        );
        let sessions = adapters::sessions::ProcessSessionRegistry::for_scope(database.pool());
        let launcher = adapters::provider::AdapterProcessLauncher::new(providers.clone());
        let connection_coordinator = || {
            services::connections::ConnectionCoordinator::new(
                connection_repository.clone(),
                launcher.clone(),
                sessions.clone(),
            )
        };
        let discovery = storage::discovery::ConnectionDiscoveryStore::new(database.pool());
        discovery.fail_interrupted().await?;
        for connection in connection_repository.list_connections().await? {
            if connection.status == services::connections::ConnectionStatus::Ready {
                discovery
                    .enqueue(connection.connection_id, random_uuid()?)
                    .await?;
            }
        }
        let catalog = services::catalog::CatalogService {
            store: storage::catalog::CatalogStore::new(database.pool()),
            gateway: std::sync::Arc::new(adapters::provider::library::ProcessGateway::new(
                sessions.clone(),
            )),
        };
        catalog.store.recover().await?;
        let mappings = services::mappings::MappingService::new(
            storage::mappings::MappingStore::new(database.pool()),
            data_directory,
        );
        let sync = services::sync::SyncService::new(
            storage::policies::PolicyStore::new(database.pool()),
            storage::sync::SyncStore::new(database.pool()),
            catalog.clone(),
            mappings.clone(),
        );
        sync.store.recover().await?;

        let stop = tokio::sync::watch::Sender::new(false);
        let mut workers = Vec::new();
        for _ in 0..DISCOVERY_WORKERS {
            let discovery = services::connections::discovery::DiscoveryWorker::new(
                discovery.clone(),
                connection_coordinator(),
            );
            let shutdown = stop.subscribe();
            workers.push(tokio::spawn(async move {
                workers::runner::run_worker("discovery", shutdown, || discovery.cycle()).await;
            }));
        }
        workers.extend([
            tokio::spawn({
                let catalog = catalog.clone();
                let shutdown = stop.subscribe();
                async move {
                    workers::runner::run_worker("catalog schedule", shutdown, || {
                        catalog.store.schedule_scans()
                    })
                    .await;
                }
            }),
            tokio::spawn({
                let catalog = catalog.clone();
                let shutdown = stop.subscribe();
                async move {
                    workers::runner::run_worker("catalog scans", shutdown, || catalog.scan_next())
                        .await;
                }
            }),
            tokio::spawn({
                let mappings = mappings.clone();
                let shutdown = stop.subscribe();
                async move {
                    workers::runner::run_worker("mappings", shutdown, || mappings.check_next())
                        .await;
                }
            }),
            tokio::spawn({
                let sync = sync.clone();
                let shutdown = stop.subscribe();
                async move {
                    workers::runner::run_worker("synchronization", shutdown, || sync.work()).await;
                }
            }),
        ]);
        Ok(Self {
            sync,
            catalog,
            discovery: std::sync::Arc::new(discovery),
            connection_coordinator: std::sync::Arc::new(connection_coordinator()),
            connections: std::sync::Arc::new(services::connections::ConnectionService::new(
                connection_repository,
                sessions.clone(),
                providers.clone(),
            )),
            providers,
            mappings,
            database,
            sessions,
            stop,
            workers,
        })
    }

    pub async fn shutdown(self) -> Result<(), storage::database::DatabaseError> {
        self.stop.send_replace(true);
        for worker in self.workers {
            let _ = worker.await;
        }
        let _ = self.sessions.retire_all().await.inspect_err(|error| {
            tracing::error!(%error, "provider processes could not be stopped");
        });
        self.database.shutdown().await
    }
}

pub(crate) fn random_uuid() -> Result<uuid::Uuid, getrandom::Error> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)?;
    Ok(uuid::Builder::from_random_bytes(bytes).into_uuid())
}
