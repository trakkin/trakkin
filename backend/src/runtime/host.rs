pub use super::workers::WorkerFailure;

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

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
        assets::BinaryAssetService,
        auth::{AuthConfig, AuthService},
        connections::{
            ConnectionCoordinator, ConnectionService, ConnectionStatus, discovery::DiscoveryWorker,
        },
        instance::InstanceService,
        providers::{PostgresProviderRegistry, ProbedProviderRegistry, RESTORE_REFRESH_REQUIRED},
    },
    storage::{
        assets::PostgresProviderAccessRepository,
        auth::AuthStore,
        catalog::CatalogStore,
        connections::{
            ConnectionMasterKey, ConnectionPersistenceError, PostgresConnectionRepository,
        },
        database::{DatabaseError, DatabaseRuntime},
        discovery::{ConnectionDiscoveryStore, DiscoveryError},
        mappings::{MappingStore, MappingUpdates},
    },
};

const DISCOVERY_WORKERS: usize = 2;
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
    #[error("a managed restore marker cannot be applied to an external database")]
    RestoreTarget,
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
    pub async fn prepare_restore(&self, data_directory: &Path) -> Result<(), HostError> {
        let marker = data_directory.join(crate::runtime::backup::RESTORE_MARKER);
        if !self.database.is_managed() && marker.try_exists().map_err(DatabaseError::from)? {
            return Err(HostError::RestoreTarget);
        }
        let pool = self.database.pool();
        let mut transaction = pool.begin().await.map_err(DatabaseError::from)?;
        sqlx::query(
            "UPDATE provider_sources SET restore_quarantined = TRUE, last_error = $1
    ",
        )
        .bind(RESTORE_REFRESH_REQUIRED)
        .execute(&mut *transaction)
        .await
        .map_err(DatabaseError::from)?;
        sqlx::raw_sql(
            r#"
DELETE FROM login_sessions;
DELETE FROM instance_backups;
UPDATE instance_settings SET options = options - 'TRAKKIN_APP_BACKUP_ENABLED' WHERE singleton;
UPDATE connections SET status = 'unavailable'
WHERE status IN ('ready', 'pending');
UPDATE connection_discoveries
SET status = 'cancelled', finished_at = current_timestamp
WHERE NOT terminal;
UPDATE catalog_scans
SET status = 'failed', finished_at = current_timestamp,
    error = 'Restore interrupted the scan. Reconnect and scan again.'
WHERE status IN ('running', 'queued');
UPDATE catalog_source_updates SET restore_pending = TRUE;
UPDATE sync_policies
SET enabled = FALSE, revision = revision + 1,
    next_run_at = NULL, pending_at = NULL, pending_trigger = NULL
WHERE enabled;
DELETE FROM sync_deliveries;
UPDATE sync_writes
SET delivery_lease = NULL, status = 'uncertain',
    error = 'Sent before backup. Check the destination before resuming.'
WHERE status IN ('dispatching', 'reading_back');
UPDATE sync_writes
SET delivery_lease = NULL, status = 'blocked',
    error = 'This plan predates the restore. Reconnect and preview again.'
WHERE status IN ('queued', 'review');
UPDATE sync_runs
SET status = 'failed', planning_lease = NULL, planning_until = NULL
WHERE status IN ('queued', 'planning', 'previewed', 'awaiting_review', 'applying');
"#,
        )
        .execute(&mut *transaction)
        .await
        .map_err(DatabaseError::from)?;
        transaction.commit().await.map_err(DatabaseError::from)?;
        if !self.database.is_managed() {
            return Ok(());
        }
        match std::fs::remove_file(marker) {
            Ok(()) => std::fs::File::open(data_directory)
                .and_then(|directory| directory.sync_all())
                .map_err(DatabaseError::from)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(DatabaseError::from(error).into()),
        }
        Ok(())
    }

    #[cfg(feature = "embedded-database")]
    pub async fn start(
        data_directory: &Path,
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
        data_directory: &Path,
        public_url: PublicUrl,
        bind_address: Option<SocketAddr>,
        auth: &AuthConfig,
    ) -> Result<InstanceService, HostError> {
        if data_directory
            .join(crate::runtime::backup::RESTORE_MARKER)
            .try_exists()
            .map_err(DatabaseError::from)?
        {
            self.prepare_restore(data_directory).await?;
        }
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
        mut instance: InstanceService,
    ) -> Result<HostRuntime, HostError> {
        let pool = self.database.pool();
        instance.backups_available &= data_directory.join("master.key").is_file();
        if instance.backups_available {
            sqlx::query(
                "UPDATE instance_backups SET
    finished_at = current_timestamp, error = 'Interrupted by shutdown'
WHERE finished_at IS NULL",
            )
            .execute(&pool)
            .await
            .map_err(DatabaseError::from)?;
        }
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
        let provider_management = ProbedProviderRegistry::new(provider_registry.clone())
            .with_connections(connection_repository.clone());
        let provider_access = PostgresProviderAccessRepository::new(pool.clone());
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
            binary_assets: Arc::new(BinaryAssetService::new(
                provider_access.clone(),
                sessions.clone(),
            )),
            providers,
            mappings: mappings.clone(),
        };
        let (shutdown_sender, shutdown_receiver) = watch::channel(false);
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
        workers.spawn("authentication expiry", {
            let sessions = sessions.clone();
            let shutdown = shutdown_receiver.clone();
            async move {
                crate::workers::runner::run_worker("authentication expiry", shutdown, || async {
                    sessions
                        .retire_expired_authentications(OffsetDateTime::now_utc())
                        .await;
                    Ok::<_, std::convert::Infallible>(false)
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
        if application.instance.backups_available {
            workers.spawn(
                "backups",
                super::backup::run(
                    application.instance.clone(),
                    data_directory,
                    provider_registry,
                    shutdown_receiver.clone(),
                ),
            );
        }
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
            "catalog watches",
            catalog.clone().run_watches(shutdown_receiver.clone()),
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
        workers.spawn("catalog scans", async move {
            crate::workers::runner::run_worker("catalog scans", shutdown_receiver, || {
                catalog.scan_next()
            })
            .await;
        });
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

#[cfg(all(test, feature = "embedded-database"))]
mod tests {
    use time::OffsetDateTime;

    use super::{AuthConfig, ConnectionMasterKey, Host, HostError, PublicUrl};
    use crate::models::auth::OWNER_ID;

    async fn remove_remote_sources(pool: &sqlx::PgPool) {
        sqlx::query("DELETE FROM provider_sources")
            .execute(pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM mapping_sources WHERE kind = 'git'")
            .execute(pool)
            .await
            .unwrap();
    }

    #[tokio::test]
    #[cfg(target_os = "linux")]
    async fn startup_recovery_is_bounded_and_does_not_wait_for_slow_provider_processes() {
        use std::{os::unix::fs::PermissionsExt, time::Duration};

        use sha2::{Digest, Sha256};
        use tokio::time::{sleep, timeout};
        use uuid::Uuid;

        use crate::{
            models::providers::ProviderLaunchResolver,
            services::providers::PostgresProviderRegistry,
        };

        let directory = tempfile::tempdir().unwrap();
        let host = Host::start(directory.path(), OffsetDateTime::now_utc())
            .await
            .unwrap();
        let pool = host.database.pool();
        remove_remote_sources(&pool).await;
        let source = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO provider_sources (id, repository_url, trusted_at) VALUES (
    $1, 'https://127.0.0.1:1/providers', CURRENT_TIMESTAMP
)
",
        )
        .bind(source)
        .execute(&pool)
        .await
        .unwrap();
        let provider = format!("{source}/dev.trakkin.slow");
        let artifact = Uuid::new_v4();
        let artifact_dir = directory
            .path()
            .join("providers/artifacts")
            .join(artifact.to_string());
        std::fs::create_dir_all(&artifact_dir).unwrap();
        let executable = artifact_dir.join("provider");
        let starts = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = starts.local_addr().unwrap().port();
        let script = format!("#!/bin/bash\nexec 3<>/dev/tcp/127.0.0.1/{port}\nread -r <&3\n");
        std::fs::write(&executable, &script).unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o500)).unwrap();
        let arch = match std::env::consts::ARCH {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            arch => arch,
        };
        let platform = format!("linux/{arch}");
        sqlx::query(
            "INSERT INTO providers (
    provider_id,
    artifact_id,
    source_id,
    version,
    platform,
    index_digest,
    manifest_digest,
    metadata_digest,
    binary_digest,
    metadata,
    update_policy,
    installed_at,
    updated_at
) VALUES (
    $1, $2, $3, '0.0.0', $4, $5, $5, $5, $5, $6, 'manual',
    CURRENT_TIMESTAMP, CURRENT_TIMESTAMP
)
",
        )
        .bind(&provider)
        .bind(artifact)
        .bind(source)
        .bind(&platform)
        .bind(format!("sha256:{}", hex::encode(Sha256::digest(script))))
        .bind(serde_json::json!({
            "schema": trakkin_provider_release::PROVIDER_SCHEMA,
            "protocol": trakkin_provider_sdk::PROTOCOL_VERSION.to_string(),
            "id": "dev.trakkin.slow",
            "name": "Stalled fixture",
            "version": "0.0.0",
            "platforms": [platform],
        }))
        .execute(&pool)
        .await
        .unwrap();
        let runtime_dir = directory.path().join("runtime");
        let registry = PostgresProviderRegistry::new(
            pool.clone(),
            directory.path().join("providers"),
            runtime_dir.clone(),
        );
        sqlx::query(
            "UPDATE provider_sources SET restore_quarantined = TRUE WHERE id = $1
",
        )
        .bind(source)
        .execute(&pool)
        .await
        .unwrap();
        assert!(matches!(
            registry.resolve_provider(&provider).await,
            Err(crate::models::providers::ProviderLaunchError::InvalidInstallation { reason, .. }) if reason == "provider source execution trust is not active"
        ));
        sqlx::query(
            "UPDATE provider_sources SET restore_quarantined = FALSE WHERE id = $1
",
        )
        .bind(source)
        .execute(&pool)
        .await
        .unwrap();

        assert!(registry.resolve_provider(&provider).await.is_err());
        sqlx::query(
            "INSERT INTO provider_installation_authorizations (
        artifact_id,
        provider_id,
        platform,
        index_digest,
        manifest_digest,
        metadata_digest,
        binary_digest,
        metadata
    )
    SELECT
        artifact_id,
        provider_id,
        platform,
        index_digest,
        manifest_digest,
        metadata_digest,
        binary_digest,
        metadata
    FROM providers
    WHERE artifact_id = $1",
        )
        .bind(artifact)
        .execute(&pool)
        .await
        .unwrap();
        registry.resolve_provider(&provider).await.unwrap();

        let [first, unavailable, second, queued, pending] = [1, 2, 3, 4, 5].map(Uuid::from_u128);
        for (id, provider, status) in [
            (first, provider.as_str(), "ready"),
            (unavailable, "missing", "ready"),
            (second, provider.as_str(), "ready"),
            (queued, provider.as_str(), "ready"),
            (pending, provider.as_str(), "pending"),
        ] {
            sqlx::query(
                "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES ($1, $2, $3, 'Fixture', $4, to_timestamp(0), to_timestamp(0))
",
            )
            .bind(id)
            .bind(OWNER_ID)
            .bind(provider)
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        }
        let discovery = host.discovery().clone();
        let existing = discovery
            .enqueue(OWNER_ID, first, Uuid::new_v4(), None)
            .await
            .unwrap();
        for (connection, order) in [(first, 0.0), (unavailable, 1.0), (second, 2.0)] {
            discovery
                .enqueue(OWNER_ID, connection, Uuid::new_v4(), None)
                .await
                .unwrap();
            sqlx::query(
                "UPDATE connection_discoveries SET created_at = to_timestamp($2)
WHERE connection_id = $1
",
            )
            .bind(connection)
            .bind(order)
            .execute(&pool)
            .await
            .unwrap();
        }
        let auth = AuthConfig::default();
        let instance = host
            .instance(directory.path(), PublicUrl::default(), None, &auth)
            .await
            .unwrap();
        let runtime = timeout(
            Duration::from_secs(4),
            host.into_runtime(
                directory.path(),
                runtime_dir,
                ConnectionMasterKey::new([0; 32]),
                auth,
                instance,
            ),
        )
        .await
        .expect("host is available before the stalled provider's bootstrap deadline")
        .unwrap();
        timeout(Duration::from_secs(4), async {
            let _providers = [
                starts.accept().await.unwrap(),
                starts.accept().await.unwrap(),
            ];
            loop {
                let first = discovery.get(first).await.unwrap().unwrap();
                let unavailable = discovery.get(unavailable).await.unwrap().unwrap();
                let second = discovery.get(second).await.unwrap().unwrap();
                if first.status == "running"
                    && unavailable.status == "failed"
                    && second.status == "running"
                {
                    assert_eq!(first.id, existing.id);
                    assert!(unavailable.error.is_some());
                    assert_eq!(
                        discovery.get(queued).await.unwrap().unwrap().status,
                        "queued"
                    );
                    break;
                }
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("one stalled connection must not prevent another worker from handling a failure");
        assert!(discovery.get(pending).await.unwrap().is_none());
        runtime.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn shutdown_closes_database_even_when_discovery_cleanup_fails() {
        let directory = tempfile::tempdir().unwrap();
        let mut host = Host::start(directory.path(), OffsetDateTime::now_utc())
            .await
            .unwrap();
        let pool = host.database.pool();
        remove_remote_sources(&pool).await;
        let failing_discovery_pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/trakkin")
            .unwrap();
        failing_discovery_pool.close().await;
        host.discovery = super::ConnectionDiscoveryStore::new(failing_discovery_pool);
        let auth = AuthConfig::default();
        let instance = host
            .instance(directory.path(), PublicUrl::default(), None, &auth)
            .await
            .unwrap();
        let runtime = host
            .into_runtime(
                directory.path(),
                directory.path().join("runtime"),
                ConnectionMasterKey::new([0; 32]),
                auth,
                instance,
            )
            .await
            .unwrap();
        assert!(!pool.is_closed());
        assert!(matches!(
            runtime.shutdown().await,
            Err(HostError::Discovery(_))
        ));
        assert!(pool.is_closed());
    }

    #[tokio::test]
    async fn restore_quarantines_trusted_sources_and_consumes_the_marker() {
        let directory = tempfile::tempdir().unwrap();
        let host =
            crate::runtime::host::Host::start(directory.path(), time::OffsetDateTime::now_utc())
                .await
                .unwrap();
        let pool = host.database.pool();
        let provider_source = uuid::Uuid::new_v4();
        sqlx::query(
            "INSERT INTO provider_sources (id, repository_url, trusted_at)
VALUES ($1, 'https://registry.example/providers', CURRENT_TIMESTAMP)
",
        )
        .bind(provider_source)
        .execute(&pool)
        .await
        .unwrap();
        std::fs::write(
            directory
                .path()
                .join(crate::runtime::backup::RESTORE_MARKER),
            [],
        )
        .unwrap();
        host.prepare_restore(directory.path()).await.unwrap();
        let provider_quarantined: bool = sqlx::query_scalar(
            "SELECT restore_quarantined FROM provider_sources WHERE id = $1
    ",
        )
        .bind(provider_source)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert!(provider_quarantined);
        assert!(
            !directory
                .path()
                .join(crate::runtime::backup::RESTORE_MARKER)
                .exists()
        );
        host.shutdown().await.unwrap();
    }
}
