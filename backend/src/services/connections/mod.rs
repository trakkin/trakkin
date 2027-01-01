mod coordinator;
mod discovery;

pub use coordinator::ConnectionCoordinator;
pub use discovery::DiscoveryWorker;

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    adapters::sessions::ProcessSessionRegistry,
    error::{ApplicationError, ApplicationErrorCode},
    models::{
        connections::{
            Connection, ConnectionChecks, ConnectionDeletionImpact, ConnectionDirectoryEntry,
            ConnectionLibrary, CreateConnection, LibrarySelection, ReconfigureConnection,
        },
        cron,
        providers::ProviderRegistryApi,
    },
    services::providers::ProviderService,
    storage::connections::ConnectionStore,
};

#[derive(Clone)]
pub struct ConnectionService {
    store: ConnectionStore,
    sessions: ProcessSessionRegistry,
    providers: ProviderService,
}

impl ConnectionService {
    pub fn new(
        store: ConnectionStore,
        sessions: ProcessSessionRegistry,
        providers: ProviderService,
    ) -> Self {
        Self {
            store,
            sessions,
            providers,
        }
    }

    pub async fn directory(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<ConnectionDirectoryEntry>, ApplicationError> {
        Ok(self.store.directory(user_id).await?)
    }

    pub async fn create(&self, command: CreateConnection) -> Result<Connection, ApplicationError> {
        command.validate()?;
        self.providers
            .ensure_provider_installed(&command.provider_id)
            .await?;
        let setting_count = command.settings.len();
        let secret_count = command.secrets.len();
        let connection = self.store.create(command).await?;
        tracing::info!(
            event.name = "connection.created",
            connection.id = %connection.id,
            provider.id = connection.provider_id,
            setting.count = setting_count,
            secret.count = secret_count,
            "connection created"
        );
        Ok(connection)
    }

    pub async fn rename(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        display_name: &str,
    ) -> Result<Connection, ApplicationError> {
        if display_name.is_empty() {
            return Err(ApplicationError::invalid(
                "Enter a name for the connection.",
            ));
        }
        self.store.require_ownership(user_id, connection_id).await?;
        let connection = self.store.rename(connection_id, display_name).await?;
        tracing::info!(
            event.name = "connection.renamed",
            connection.id = %connection_id,
            "connection renamed"
        );
        Ok(connection)
    }

    pub async fn update_checks(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        checks: ConnectionChecks,
    ) -> Result<Connection, ApplicationError> {
        self.store.require_ownership(user_id, connection_id).await?;
        let next_scan_at = checks
            .timer
            .as_deref()
            .map(|timer| cron::next(timer, OffsetDateTime::now_utc()))
            .transpose()
            .map_err(|error| {
                ApplicationError::field(
                    ApplicationErrorCode::InvalidField,
                    "Check the timer.",
                    "timer",
                    "invalid_cron",
                    error.to_string(),
                )
            })?;
        Ok(self
            .store
            .update_checks(connection_id, checks, next_scan_at)
            .await?)
    }

    pub async fn reconfigure(
        &self,
        user_id: Uuid,
        command: ReconfigureConnection,
    ) -> Result<Connection, ApplicationError> {
        command.validate()?;
        let connection_id = command.connection_id;
        let setting_count = command.settings.len();
        let secret_patch_count = command.secret_patches.len();
        let transition = self.sessions.transition(connection_id).await?;
        self.store.require_ownership(user_id, connection_id).await?;
        transition.retire_all().await?;
        let connection = self.store.reconfigure(command).await?;
        tracing::info!(
            event.name = "connection.reconfigured",
            connection.id = %connection_id,
            setting.count = setting_count,
            secret_patch.count = secret_patch_count,
            "connection reconfigured"
        );
        Ok(connection)
    }

    pub async fn libraries(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
    ) -> Result<Vec<ConnectionLibrary>, ApplicationError> {
        self.store.require_ownership(user_id, connection_id).await?;
        Ok(self.store.libraries(connection_id).await?)
    }

    pub async fn select_libraries(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        selection: LibrarySelection,
    ) -> Result<Vec<ConnectionLibrary>, ApplicationError> {
        let _transition = self.sessions.transition(connection_id).await?;
        self.store.require_ownership(user_id, connection_id).await?;
        self.store
            .select_libraries(connection_id, selection)
            .await?;
        let libraries = self.store.libraries(connection_id).await?;
        tracing::info!(
            event.name = "connection.libraries_selected",
            connection.id = %connection_id,
            library.count = libraries.len(),
            library.included_count = libraries.iter().filter(|library| library.included).count(),
            "connection libraries selected"
        );
        for library in &libraries {
            tracing::info!(
                event.name = "connection.library",
                connection.id = %connection_id,
                library.id = %library.id,
                library.included = library.included,
                library.availability = ?library.availability,
                "connection library status"
            );
        }
        Ok(libraries)
    }

    pub async fn deletion_impact(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
    ) -> Result<ConnectionDeletionImpact, ApplicationError> {
        self.store.require_ownership(user_id, connection_id).await?;
        Ok(self.store.deletion_impact(connection_id).await?)
    }

    /// Disconnects, and with `forget` also deletes the libraries and everything read from them.
    pub async fn delete(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        forget: bool,
    ) -> Result<ConnectionDeletionImpact, ApplicationError> {
        let transition = self.sessions.transition(connection_id).await?;
        self.store.require_ownership(user_id, connection_id).await?;
        // Disable the connection first so no new work starts while the provider shuts down.
        let impact = self.store.begin_deletion(connection_id, forget).await?;
        transition.retire_all().await?;
        self.store.finish_deletion(connection_id, forget).await?;
        tracing::info!(
            event.name = "connection.disconnected",
            connection.id = %connection_id,
            connection.forgotten = forget,
            library.count = impact.library_count,
            "connection disconnected"
        );
        Ok(impact)
    }

    pub(crate) async fn retire_deleted(&self, connection_ids: Vec<Uuid>) {
        for connection_id in connection_ids {
            if let Ok(transition) = self.sessions.transition(connection_id).await
                && let Err(error) = transition.retire_all().await
            {
                tracing::warn!(
                    connection.id = %connection_id,
                    %error,
                    "provider retirement failed after a user was deleted"
                );
            }
        }
    }
}

#[cfg(all(test, feature = "embedded-database"))]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{
        models::{auth::ADMIN_ID, connections::ConnectionStatus},
        services::providers::ProviderStore,
        storage::connections::ConnectionMasterKey,
        testing::{TestDatabase, connections},
    };

    #[tokio::test]
    async fn reconfiguration_waits_for_admitted_connection_reads() {
        let database = TestDatabase::create().await;
        let pool = &database.pool;
        let connection = Uuid::new_v4();
        connections::seed(pool, ADMIN_ID, connection, "fixture", "ready").await;
        let sessions = ProcessSessionRegistry::new(pool.clone());
        let directory = database.path();
        let providers = ProviderStore::new(pool.clone(), directory, directory);
        let service = ConnectionService::new(
            ConnectionStore::new(pool.clone(), ConnectionMasterKey::new([7; 32])),
            sessions.clone(),
            ProviderService::new(providers),
        );
        let work = sessions.read(connection).await.unwrap();
        let command = ReconfigureConnection {
            connection_id: connection,
            settings: Vec::new(),
            secret_patches: Vec::new(),
        };
        let reconfigure = service.reconfigure(ADMIN_ID, command);
        tokio::pin!(reconfigure);
        let waited = tokio::time::timeout(Duration::from_millis(50), &mut reconfigure).await;
        assert!(waited.is_err());
        let current = service.store.connection(connection).await;
        assert_eq!(current.unwrap().unwrap().status, ConnectionStatus::Ready);
        assert!(sessions.read(Uuid::new_v4()).await.is_ok());
        drop(work);
        assert_eq!(reconfigure.await.unwrap().status, ConnectionStatus::Pending);
    }
}
