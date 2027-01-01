pub use super::workers::WorkerFailure;

use std::{net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use thiserror::Error;
use time::OffsetDateTime;
use tokio::sync::watch;
use trakkin_web::PublicUrl;

use super::workers::RuntimeWorkers;
use crate::{
    Application,
    adapters::{
        provider::{AdapterProcess, AdapterProcessLauncher},
        sessions::{ConnectionSessionRetirementError, ProcessSessionRegistry},
    },
    error::ApplicationError,
    services::{
        auth::{AuthConfig, AuthService},
        connections::{
            ConnectionCoordinator, ConnectionService, ConnectionStatus, discovery::DiscoveryWorker,
        },
        images::ImageService,
        instance::InstanceService,
        providers::{PostgresProviderRegistry, ProbedProviderRegistry},
    },
    storage::{
        auth::AuthStore,
        catalog::CatalogStore,
        connections::{
            ConnectionMasterKey, ConnectionPersistenceError, PostgresConnectionRepository,
        },
        database::{DatabaseError, DatabaseRuntime},
        discovery::{ConnectionDiscoveryStore, DiscoveryError},
        images::PostgresImageRepository,
        mappings::{MappingStore, MappingUpdates},
    },
};

const DISCOVERY_WORKERS: usize = 2;
const SCAN_WORKERS: usize = 2;
const WORKER_SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_secs(5);

pub struct Host {
    database: DatabaseRuntime,
    started_at: OffsetDateTime,
    discovery: ConnectionDiscoveryStore,
}

pub struct RunningHost {
    host: Host,
    runtime: HostRuntime,
}

struct HostRuntime {
    application: Arc<Application>,
    sessions: ProcessSessionRegistry<AdapterProcess>,
    shutdown_sender: watch::Sender<bool>,
    workers: RuntimeWorkers,
}

#[derive(Debug, Error)]
pub enum HostError {
    #[error(transparent)]
    Worker(#[from] WorkerFailure),
    #[error(transparent)]
    Catalog(#[from] crate::storage::catalog::Error),
    #[error(transparent)]
    Database(#[from] DatabaseError),
    #[error(transparent)]
    Discovery(#[from] DiscoveryError),
    #[error("could not allocate a recovery job ID: {0}")]
    Random(#[from] getrandom::Error),
    #[error("instance settings could not be loaded: {0}")]
    Instance(#[source] ApplicationError),
    #[error("authentication setup failed: {0}")]
    Authentication(#[source] ApplicationError),
    #[error("provider registry startup failed: {0}")]
    ProviderRegistry(#[source] ApplicationError),
    #[error("connection session recovery failed: {0}")]
    ConnectionRecovery(#[source] ConnectionPersistenceError),
    #[error("mapping startup recovery failed: {0}")]
    Mappings(#[source] ApplicationError),
    #[error("one or more adapter processes could not be retired")]
    ConnectionRetirement(#[from] ConnectionSessionRetirementError),
}

impl Host {
    pub async fn start(
        data_directory: &std::path::Path,
        started_at: OffsetDateTime,
    ) -> Result<Self, HostError> {
        let database = DatabaseRuntime::start(data_directory).await?;
        Self::from_database(database, started_at).await
    }

    pub async fn connect(
        database_url: &str,
        started_at: OffsetDateTime,
    ) -> Result<Self, HostError> {
        let database = DatabaseRuntime::connect(database_url).await?;
        Self::from_database(database, started_at).await
    }

    pub fn discovery(&self) -> &ConnectionDiscoveryStore {
        &self.discovery
    }

    pub async fn instance(
        &self,
        public_url: PublicUrl,
        bind_address: Option<SocketAddr>,
        auth: &AuthConfig,
    ) -> Result<InstanceService, HostError> {
        InstanceService::start(
            self.database.pool(),
            public_url,
            bind_address,
            auth.provider.is_some(),
            self.database.is_managed(),
            self.started_at,
        )
        .await
        .map_err(HostError::Instance)
    }

    pub async fn into_runtime(
        self,
        data_directory: impl Into<PathBuf>,
        provider_runtime_directory: impl Into<PathBuf>,
        connection_master_key: ConnectionMasterKey,
        auth: AuthConfig,
        instance: InstanceService,
    ) -> Result<RunningHost, HostError> {
        match self
            .start_runtime(
                data_directory.into(),
                provider_runtime_directory.into(),
                connection_master_key,
                auth,
                instance,
            )
            .await
        {
            Ok(runtime) => Ok(RunningHost {
                host: self,
                runtime,
            }),
            Err(error) => {
                let _ = self.shutdown().await.inspect_err(|error| {
                    tracing::error!(%error, "database cleanup after startup failure failed");
                });
                Err(error)
            }
        }
    }

    async fn start_runtime(
        &self,
        data_directory: PathBuf,
        provider_runtime_directory: PathBuf,
        connection_master_key: ConnectionMasterKey,
        auth: AuthConfig,
        instance: InstanceService,
    ) -> Result<HostRuntime, HostError> {
        let pool = self.database.pool();
        let auth = AuthService::start(
            AuthStore::new(
                pool.clone(),
                connection_master_key.clone(),
                instance.preferences.subscribe(),
            ),
            auth,
            instance.public_url.clone(),
        )
        .await
        .map_err(HostError::Authentication)?;
        let mappings = Arc::new(
            MappingStore::open(pool.clone(), &data_directory.join("mapping-repositories"))
                .await
                .map_err(HostError::Mappings)?,
        );
        let mapping_updates = MappingUpdates::new(mappings.clone());
        let provider_registry = PostgresProviderRegistry::new(
            pool.clone(),
            data_directory.join("providers"),
            provider_runtime_directory,
        );
        provider_registry
            .reconcile()
            .await
            .map_err(HostError::ProviderRegistry)?;
        let connection_repository =
            PostgresConnectionRepository::new(pool.clone(), connection_master_key);
        let sessions = ProcessSessionRegistry::<AdapterProcess>::for_scope(pool.clone());
        let launcher = AdapterProcessLauncher::new(provider_registry.clone());
        self.queue_connection_recovery(&connection_repository)
            .await?;
        let provider_management = ProbedProviderRegistry::new(provider_registry)
            .with_connections(connection_repository.clone());
        let images = PostgresImageRepository::new(pool.clone());
        let providers = Arc::new(provider_management.clone());
        let catalog_store = CatalogStore::new(pool.clone());
        catalog_store.recover().await?;
        let catalog = crate::services::catalog::CatalogService {
            store: catalog_store.clone(),
            gateway: Arc::new(crate::adapters::provider::library::ProcessGateway::new(
                sessions.clone(),
            )),
        };
        let sync_store = crate::storage::sync::SyncStore::new(pool.clone());
        let sync =
            crate::services::sync::SyncService::new(catalog.clone(), mappings.clone(), sync_store);
        let (shutdown_sender, shutdown_receiver) = watch::channel(false);
        let mut application = Application {
            activity: crate::storage::activity::ActivityStore::new(pool.clone()),
            auth: Arc::new(auth),
            instance,
            notifications: crate::services::notifications::InAppNotifier::new(pool.clone()),
            operations: crate::services::operations::OperationsService::new(pool.clone()),
            sync: sync.clone(),
            catalog: catalog.clone(),
            discovery: Arc::new(self.discovery.clone()),
            connections: Arc::new(ConnectionService::new(
                connection_repository.clone(),
                sessions.clone(),
                providers.clone(),
            )),
            connection_interaction: Arc::new(ConnectionCoordinator::new(
                connection_repository.clone(),
                launcher.clone(),
                sessions.clone(),
            )),
            images: Arc::new(ImageService::new(images, sessions.clone())),
            providers,
            mappings: mappings.clone(),
            shutdown: shutdown_receiver.clone(),
        };
        let mut workers = RuntimeWorkers::default();
        for _ in 0..DISCOVERY_WORKERS {
            let discovery = DiscoveryWorker::new(
                self.discovery.clone(),
                ConnectionCoordinator::new(
                    connection_repository.clone(),
                    launcher.clone(),
                    sessions.clone(),
                ),
            );
            let shutdown = shutdown_receiver.clone();
            workers.spawn("discovery", async move {
                crate::workers::runner::run_worker("discovery", shutdown, || discovery.cycle())
                    .await;
            });
        }
        workers.spawn("provider sessions", {
            let sessions = sessions.clone();
            let discovery = self.discovery.clone();
            let shutdown = shutdown_receiver.clone();
            async move {
                crate::workers::runner::run_worker("provider sessions", shutdown, || async {
                    sessions
                        .retire_expired_authentications(OffsetDateTime::now_utc())
                        .await;
                    for (connection, retired) in sessions.matching_sessions(AdapterProcess::exited) {
                        let Ok(transition) = sessions.transition(connection).await else { break };
                        if !retired.is_cancelled() && transition.authentication().is_none()
                            && discovery.provider_exited(connection).await? {
                            drop(transition.take_ready());
                            tracing::warn!(%connection, "Provider stopped unexpectedly; reconnect scheduled");
                        }
                    }
                    Ok::<_, crate::storage::discovery::DiscoveryError>(false)
                })
                .await;
            }
        });
        workers.spawn("provider updates", {
            let shutdown = shutdown_receiver.clone();
            async move {
                crate::workers::runner::run_worker("provider updates", shutdown, || {
                    provider_management.refresh_due_source(OffsetDateTime::now_utc())
                })
                .await;
            }
        });
        workers.spawn("application updates", {
            let instance = application.instance.clone();
            let shutdown = shutdown_receiver.clone();
            async move { instance.check_releases(shutdown).await }
        });
        workers.spawn(
            "mapping updates",
            mapping_updates.run(shutdown_receiver.clone()),
        );
        workers.spawn(
            "notices",
            super::notices::run(pool.clone(), shutdown_receiver.clone()),
        );
        workers.spawn("sync schedule", {
            let sync = sync.clone();
            let shutdown = shutdown_receiver.clone();
            async move {
                crate::workers::runner::run_worker("sync schedule", shutdown, || {
                    sync.schedule_next()
                })
                .await;
            }
        });
        workers.spawn("sync planning", {
            let sync = sync.clone();
            let shutdown = shutdown_receiver.clone();
            async move {
                crate::workers::runner::run_worker("sync planning", shutdown, || sync.plan_next())
                    .await;
            }
        });
        workers.spawn("sync delivery", {
            let shutdown = shutdown_receiver.clone();
            async move {
                crate::workers::runner::run_worker("sync delivery", shutdown, || {
                    sync.execute_next()
                })
                .await;
            }
        });
        workers.spawn(
            "catalog following",
            catalog.clone().run_following(shutdown_receiver.clone()),
        );
        let history = catalog.store.clone();
        let preferences = application.instance.preferences.subscribe();
        let mut shutdown = shutdown_receiver.clone();
        workers.spawn("catalog retention", async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(3600));
            loop {
                tokio::select! {
                    _ = shutdown.changed() => break,
                    _ = interval.tick() => {
                        let days = preferences.borrow().recovery_days;
                        if let Err(error) = history.prune_history(days).await {
                            tracing::error!(%error, "catalog history cleanup failed");
                        }
                    }
                }
            }
        });
        let scans = catalog.store.clone();
        let shutdown = shutdown_receiver.clone();
        workers.spawn("catalog schedule", async move {
            crate::workers::runner::run_worker("catalog schedule", shutdown, || {
                scans.schedule_scans()
            })
            .await;
        });
        for _ in 0..SCAN_WORKERS {
            let catalog = catalog.clone();
            let shutdown = shutdown_receiver.clone();
            workers.spawn("catalog scans", async move {
                crate::workers::runner::run_worker("catalog scans", shutdown, || {
                    catalog.scan_next()
                })
                .await;
            });
        }
        application.instance.workers = std::mem::take(&mut workers.handles);
        Ok(HostRuntime {
            application: Arc::new(application),
            sessions,
            shutdown_sender,
            workers,
        })
    }

    async fn queue_connection_recovery(
        &self,
        repository: &PostgresConnectionRepository,
    ) -> Result<(), HostError> {
        let connections = repository
            .list_connections()
            .await
            .map_err(HostError::ConnectionRecovery)?;
        for connection in connections
            .into_iter()
            .filter(|c| c.status == ConnectionStatus::Ready)
        {
            let connection_id = connection.connection_id;
            if let Err(error) = self
                .discovery
                .enqueue(
                    connection.user_id,
                    connection_id,
                    crate::random_uuid()?,
                    None,
                )
                .await
            {
                tracing::warn!(%connection_id, %error, "could not queue connection recovery");
            }
        }
        Ok(())
    }

    pub async fn shutdown(self) -> Result<(), HostError> {
        self.database.shutdown().await?;
        Ok(())
    }

    pub async fn from_database(
        database: DatabaseRuntime,
        started_at: OffsetDateTime,
    ) -> Result<Self, HostError> {
        let discovery = ConnectionDiscoveryStore::new(database.pool());
        if let Err(error) = discovery.recover().await {
            let _ = database.shutdown().await.inspect_err(|error| {
                tracing::error!(%error, "database cleanup after startup failure failed");
            });
            return Err(error.into());
        }
        Ok(Self {
            database,
            started_at,
            discovery,
        })
    }
}

impl RunningHost {
    pub fn application(&self) -> Arc<Application> {
        Arc::clone(&self.runtime.application)
    }

    pub(super) async fn wait_for_worker_failure(&mut self) -> WorkerFailure {
        self.runtime.workers.wait_for_failure().await
    }

    pub(super) fn begin_shutdown(&self) {
        self.runtime.sessions.stop_dispatch();
        let _ = self.runtime.shutdown_sender.send(true);
    }

    pub async fn shutdown(self) -> Result<(), HostError> {
        let worker_count = self.runtime.workers.len();
        let session_count = self.runtime.sessions.len();
        tracing::info!(worker_count, session_count, "shutting down host runtime");
        self.begin_shutdown();
        let worker_failure = self
            .runtime
            .workers
            .finish(WORKER_SHUTDOWN_GRACE_PERIOD)
            .await;
        let discovery = self.host.discovery.recover().await.inspect_err(|error| {
            tracing::error!(%error, "interrupted discoveries could not be requeued");
        });
        let retirement = self
            .runtime
            .sessions
            .retire_all()
            .await
            .inspect_err(|error| {
                tracing::error!(%error, "provider sessions could not be retired");
            });
        let database = self.host.shutdown().await.inspect_err(|error| {
            tracing::error!(%error, "database shutdown failed");
        });
        if let Some(failure) = worker_failure {
            return Err(failure.into());
        }
        discovery?;
        retirement?;
        database?;
        tracing::info!(worker_count, session_count, "host runtime stopped");
        Ok(())
    }
}

#[cfg(all(test, unix, feature = "embedded-database"))]
mod tests;
