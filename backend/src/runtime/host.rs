pub use super::workers::WorkerFailure;

use std::{collections::BTreeMap, net::SocketAddr, path::PathBuf, sync::Arc, time::Duration};

use thiserror::Error;
use time::OffsetDateTime;
use tokio::sync::watch;
use trakkin_web::PublicUrl;

use super::{notifications, workers::RuntimeWorkers};
use crate::{
    Application,
    adapters::{
        provider::{ProviderLauncher, ProviderProcess, library::ProcessGateway},
        sessions::{ProcessSessionRegistry, RetirementError},
    },
    error::ApplicationError,
    models::connections::ConnectionStatus,
    services::{
        auth::{AuthConfig, AuthService},
        catalog::CatalogService,
        connections::{ConnectionCoordinator, ConnectionService, DiscoveryWorker},
        images::ImageService,
        instance::InstanceService,
        providers::ProviderService,
        sync::SyncService,
    },
    storage::{
        activity::ActivityStore,
        auth::AuthStore,
        catalog::CatalogStore,
        connections::{ConnectionError, ConnectionMasterKey, ConnectionStore},
        database::{DatabaseError, DatabaseRuntime},
        discovery::DiscoveryStore,
        images::ImageStore,
        mappings::{MappingStore, MappingUpdates},
        notifications::NotificationStore,
        operations::OperationsStore,
        providers::ProviderStore,
        sync::SyncStore,
    },
};

const DISCOVERY_WORKERS: usize = 2;
const SCAN_WORKERS: usize = 2;
const WORKER_SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_secs(5);

pub struct Host {
    database: DatabaseRuntime,
    started_at: OffsetDateTime,
    discovery: DiscoveryStore,
    mirrors: BTreeMap<String, String>,
}

pub struct RunningHost {
    host: Host,
    runtime: HostRuntime,
}

struct HostRuntime {
    application: Arc<Application>,
    sessions: ProcessSessionRegistry<ProviderProcess>,
    shutdown_sender: watch::Sender<bool>,
    workers: RuntimeWorkers,
}

#[derive(Debug, Error)]
pub enum HostError {
    #[error(transparent)]
    Worker(#[from] WorkerFailure),
    #[error(transparent)]
    Catalog(#[from] crate::storage::catalog::CatalogError),
    #[error(transparent)]
    Database(#[from] DatabaseError),
    #[error(transparent)]
    Discovery(#[from] ConnectionError),
    #[error("could not allocate a recovery job ID: {0}")]
    Random(#[from] getrandom::Error),
    #[error("instance settings could not be loaded: {0}")]
    Instance(#[source] ApplicationError),
    #[error("authentication setup failed: {0}")]
    Authentication(#[source] ApplicationError),
    #[error("provider registry startup failed: {0}")]
    ProviderRegistry(#[source] ApplicationError),
    #[error("connection session recovery failed: {0}")]
    ConnectionRecovery(#[source] ConnectionError),
    #[error("mapping startup recovery failed: {0}")]
    Mappings(#[source] ApplicationError),
    #[error("one or more adapter processes could not be retired")]
    ConnectionRetirement(#[from] RetirementError),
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

    /// Override fetch destinations for a local sandbox without changing stored repository URLs.
    pub fn with_repository_mirrors(mut self, mirrors: BTreeMap<String, String>) -> Self {
        self.mirrors = mirrors;
        self
    }

    pub fn discovery(&self) -> &DiscoveryStore {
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
                    tracing::error!(%error, "database cleanup failed during startup");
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
        let provider_registry = ProviderStore::new(
            pool.clone(),
            data_directory.join("providers"),
            provider_runtime_directory,
        )
        .with_mirrors(self.mirrors.clone());
        provider_registry
            .reconcile()
            .await
            .map_err(HostError::ProviderRegistry)?;
        let connections = ConnectionStore::new(pool.clone(), connection_master_key);
        self.queue_connection_recovery(&connections).await?;
        let sessions = ProcessSessionRegistry::new(pool.clone());
        let launcher = ProviderLauncher::new(provider_registry.clone());
        let providers =
            Arc::new(ProviderService::new(provider_registry).with_connections(connections.clone()));
        let catalog_store = CatalogStore::new(pool.clone());
        catalog_store.requeue_interrupted().await?;
        let catalog = CatalogService {
            store: catalog_store,
            gateway: Arc::new(ProcessGateway::new(sessions.clone())),
        };
        let (shutdown_sender, shutdown) = watch::channel(false);
        let mut application = Application {
            activity: ActivityStore::new(pool.clone()),
            auth: Arc::new(auth),
            instance,
            notifications: NotificationStore::new(pool.clone()),
            operations: OperationsStore::new(pool.clone()),
            sync: SyncService::new(
                catalog.clone(),
                mappings.clone(),
                SyncStore::new(pool.clone()),
            ),
            catalog,
            discovery: Arc::new(self.discovery.clone()),
            connections: Arc::new(ConnectionService::new(
                connections.clone(),
                sessions.clone(),
                (*providers).clone(),
            )),
            connection_interaction: Arc::new(ConnectionCoordinator::new(
                connections,
                launcher,
                sessions.clone(),
            )),
            images: Arc::new(ImageService::new(ImageStore::new(pool), sessions.clone())),
            providers: providers.clone(),
            mappings,
            shutdown,
        };
        let mut workers = self.start_workers(&application, &sessions, providers);
        application.instance.workers = std::mem::take(&mut workers.handles);
        Ok(HostRuntime {
            application: Arc::new(application),
            sessions,
            shutdown_sender,
            workers,
        })
    }

    fn start_workers(
        &self,
        application: &Application,
        sessions: &ProcessSessionRegistry,
        providers: Arc<ProviderService>,
    ) -> RuntimeWorkers {
        let shutdown = &application.shutdown;
        let mut workers = RuntimeWorkers::default();
        let discovery = Arc::new(DiscoveryWorker::new(
            self.discovery.clone(),
            (*application.connection_interaction).clone(),
        ));
        for _ in 0..DISCOVERY_WORKERS {
            workers.run("discovery", shutdown, &discovery, async |worker| {
                worker.discover_next().await
            });
        }
        let registry = (sessions.clone(), self.discovery.clone());
        workers.run(
            "provider sessions",
            shutdown,
            &registry,
            async |(sessions, discovery)| check_sessions(&sessions, &discovery).await,
        );
        workers.run(
            "provider updates",
            shutdown,
            &providers,
            async |providers| {
                providers
                    .refresh_due_source(OffsetDateTime::now_utc())
                    .await
            },
        );
        let instance = application.instance.clone();
        let stopping = shutdown.clone();
        workers.spawn("application updates", async move {
            instance.check_releases(stopping).await
        });

        let updates =
            MappingUpdates::new(application.mappings.clone()).with_mirrors(self.mirrors.clone());
        let stopping = shutdown.clone();
        workers.run_every(
            "mapping updates",
            Duration::from_secs(1),
            shutdown,
            move || async move {
                updates
                    .poll_due(OffsetDateTime::now_utc(), Some(&stopping))
                    .await
            },
        );
        let pool = self.database.pool();
        workers.run_every(
            "notifications",
            Duration::from_secs(15),
            shutdown,
            move || async move { notifications::refresh(&pool).await },
        );

        let sync = &application.sync;
        workers.run("sync schedule", shutdown, sync, async |sync| {
            sync.schedule_next().await
        });
        workers.run("sync planning", shutdown, sync, async |sync| {
            sync.plan_next().await
        });
        workers.run("sync delivery", shutdown, sync, async |sync| {
            sync.execute_next().await
        });

        let catalog = &application.catalog;
        workers.spawn(
            "catalog following",
            catalog.clone().run_following(shutdown.clone()),
        );
        let history = catalog.store.clone();
        let preferences = application.instance.preferences.subscribe();
        workers.run_every(
            "catalog retention",
            Duration::from_secs(3600),
            shutdown,
            move || async move {
                let days = preferences.borrow().recovery_days;
                history.prune_history(days).await
            },
        );
        workers.run(
            "catalog schedule",
            shutdown,
            &catalog.store,
            async |store| store.schedule_scans().await,
        );
        for _ in 0..SCAN_WORKERS {
            workers.run("catalog scans", shutdown, catalog, async |catalog| {
                catalog.scan_next().await
            });
        }
        workers
    }

    async fn queue_connection_recovery(&self, store: &ConnectionStore) -> Result<(), HostError> {
        let connections = store
            .connections()
            .await
            .map_err(HostError::ConnectionRecovery)?;
        for connection in connections
            .into_iter()
            .filter(|c| c.status == ConnectionStatus::Ready)
        {
            let connection_id = connection.id;
            if let Err(error) = self
                .discovery
                .queue(connection.user_id, connection_id, None)
                .await
            {
                tracing::warn!(
                    connection.id = %connection_id,
                    %error,
                    "queueing connection recovery failed"
                );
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
        let discovery = DiscoveryStore::new(database.pool());
        if let Err(error) = discovery.requeue_interrupted().await {
            let _ = database.shutdown().await.inspect_err(|error| {
                tracing::error!(%error, "database cleanup failed during startup");
            });
            return Err(error.into());
        }
        Ok(Self {
            database,
            started_at,
            discovery,
            mirrors: BTreeMap::new(),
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
        let discovery = self
            .host
            .discovery
            .requeue_interrupted()
            .await
            .inspect_err(|error| {
                tracing::error!(%error, "requeueing interrupted discoveries failed");
            });
        let retirement = self
            .runtime
            .sessions
            .retire_all()
            .await
            .inspect_err(|error| {
                tracing::error!(%error, "provider session retirement failed");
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

async fn check_sessions(
    sessions: &ProcessSessionRegistry,
    discovery: &DiscoveryStore,
) -> Result<bool, ConnectionError> {
    sessions
        .retire_expired_authentications(OffsetDateTime::now_utc())
        .await;
    for (connection_id, retired) in sessions.matching_sessions(ProviderProcess::exited) {
        let Ok(transition) = sessions.transition(connection_id).await else {
            break;
        };
        if !retired.is_cancelled()
            && transition.authentication().is_none()
            && discovery.queue_reconnect(connection_id).await?
        {
            drop(transition.take_ready());
            tracing::warn!(
                connection.id = %connection_id,
                "provider stopped unexpectedly, reconnect scheduled"
            );
        }
    }
    Ok(false)
}

#[cfg(all(test, unix, feature = "embedded-database"))]
mod tests;
