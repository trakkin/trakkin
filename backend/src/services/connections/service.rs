use uuid::Uuid;

use super::{
    BeginConnectionDeletion, ChangeConnectionChecks, ConnectionDeletionImpact,
    ConnectionDirectoryEntry, ConnectionSourceSummary, ConnectionSummary, CreateConnection,
    FinishConnectionDeletion, ReconfigureConnection, RenameConnection, SourceSelection,
};
use crate::{
    adapters::{provider::AdapterProcess, sessions::ProcessSessionRegistry},
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    models::{cron, providers::SharedProviderRegistry},
    storage::connections::PostgresConnectionRepository,
};

pub struct ConnectionService {
    connections: PostgresConnectionRepository,
    sessions: ProcessSessionRegistry<AdapterProcess>,
    providers: SharedProviderRegistry,
}

impl ConnectionService {
    pub fn new(
        connections: PostgresConnectionRepository,
        sessions: ProcessSessionRegistry<AdapterProcess>,
        providers: SharedProviderRegistry,
    ) -> Self {
        Self {
            connections,
            sessions,
            providers,
        }
    }

    pub async fn create_connection(
        &self,
        command: CreateConnection,
    ) -> Result<ConnectionSummary, ApplicationError> {
        let connection_id = command.connection_id;
        let provider_id = command.provider_id.clone();
        let setting_count = command.settings.len();
        let secret_count = command.secrets.len();
        self.providers
            .ensure_provider_installed(&command.provider_id)
            .await?;
        self.connections
            .store_connection(command)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        let connection = self
            .connections
            .get_connection_summary(connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?
            .ok_or_else(|| {
                ApplicationError::new(
                    ApplicationErrorCode::Internal,
                    "stored connection could not be loaded",
                )
            })?;
        tracing::info!(
            event.name = "connection.created",
            connection.id = %connection_id,
            provider.id = %provider_id,
            setting_count,
            secret_count,
            status = ?connection.status,
            "connection created"
        );
        Ok(connection)
    }

    pub async fn directory(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<ConnectionDirectoryEntry>, ApplicationError> {
        self.connections
            .directory(user_id)
            .await
            .map_err(IntoApplicationError::into_application_error)
    }

    pub async fn rename_connection(
        &self,
        user_id: Uuid,
        command: RenameConnection,
    ) -> Result<ConnectionSummary, ApplicationError> {
        self.connections
            .require_ownership(user_id, command.connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        let connection_id = command.connection_id;
        let connection = self
            .connections
            .rename_connection(command)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        tracing::info!(event.name = "connection.renamed", connection.id = %connection_id, "Connection renamed");
        Ok(connection)
    }

    pub async fn change_checks(
        &self,
        user_id: Uuid,
        command: ChangeConnectionChecks,
    ) -> Result<ConnectionSummary, ApplicationError> {
        self.connections
            .require_ownership(user_id, command.connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        let next = command
            .checks
            .timer
            .as_deref()
            .map(|timer| cron::next(timer, command.changed_at))
            .transpose()
            .map_err(|error| {
                ApplicationError::field(
                    ApplicationErrorCode::InvalidField,
                    "Check the timer",
                    "timer",
                    "invalid_cron",
                    error.to_string(),
                )
            })?;
        self.connections
            .change_checks(command, next)
            .await
            .map_err(IntoApplicationError::into_application_error)
    }

    pub async fn reconfigure_connection(
        &self,
        user_id: Uuid,
        command: ReconfigureConnection,
    ) -> Result<ConnectionSummary, ApplicationError> {
        let connection_id = command.connection_id;
        let setting_count = command.settings.len();
        let secret_patch_count = command.secret_patches.len();
        command
            .validate()
            .map_err(IntoApplicationError::into_application_error)?;
        let transition = self
            .sessions
            .transition(connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        self.connections
            .require_ownership(user_id, command.connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        transition
            .retire_all()
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        let connection = self
            .connections
            .reconfigure_connection(command)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        tracing::info!(
            event.name = "connection.reconfigured",
            connection.id = %connection_id,
            setting_count,
            secret_patch_count,
            status = ?connection.status,
            "connection reconfigured"
        );
        Ok(connection)
    }

    pub async fn list_connection_sources(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
    ) -> Result<Vec<ConnectionSourceSummary>, ApplicationError> {
        self.connections
            .require_ownership(user_id, connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        self.connections
            .list_connection_sources(connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)
    }

    pub async fn select_connection_sources(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        selection: SourceSelection,
    ) -> Result<Vec<ConnectionSourceSummary>, ApplicationError> {
        let _transition = self
            .sessions
            .transition(connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        self.connections
            .require_ownership(user_id, connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        self.connections
            .select_connection_sources(connection_id, selection)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        let sources = self
            .connections
            .list_connection_sources(connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        tracing::info!(event.name = "connection.sources_selected", connection.id = %connection_id, source.count = sources.len(), source.included_count = sources.iter().filter(|source| source.included).count(), "Connection source selection updated");
        for source in &sources {
            tracing::info!(event.name = "connection.source", connection.id = %connection_id, source.id = %source.source_id, source.included = source.included, source.availability = ?source.availability, "Connection source status");
        }
        Ok(sources)
    }

    pub async fn connection_deletion_impact(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
    ) -> Result<ConnectionDeletionImpact, ApplicationError> {
        self.connections
            .require_ownership(user_id, connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        self.connections
            .connection_deletion_impact(connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)
    }

    pub(crate) async fn retire_deleted(&self, ids: Vec<Uuid>) {
        for id in ids {
            if let Ok(transition) = self.sessions.transition(id).await
                && transition.retire_all().await.is_err()
            {
                tracing::warn!(connection.id = %id, "Deleted account session retirement failed");
            }
        }
    }

    pub async fn delete_connection(
        &self,
        user_id: Uuid,
        command: BeginConnectionDeletion,
    ) -> Result<ConnectionDeletionImpact, ApplicationError> {
        let connection_id = command.connection_id;
        let transition = self
            .sessions
            .transition(connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        self.connections
            .require_ownership(user_id, command.connection_id)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        let forget = command.forget;
        let impact = self
            .connections
            .begin_connection_deletion(command)
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        transition
            .retire_all()
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        self.connections
            .finish_connection_deletion(FinishConnectionDeletion {
                connection_id,
                forget,
            })
            .await
            .map_err(IntoApplicationError::into_application_error)?;
        tracing::info!(
            event.name = "connection.disconnected",
            forget,
            connection.id = %connection_id,
            source_count = impact.source_count,
            discovery_count = impact.discovery_count,
            active_discovery_count = impact.active_discovery_count,
            authentication_session_count = impact.authentication_session_count,
            "connection disconnected"
        );
        Ok(impact)
    }
}

#[cfg(all(test, feature = "embedded-database"))]
mod tests {
    use std::sync::Arc;

    use time::OffsetDateTime;

    use super::{super::ConnectionStatus, *};
    use crate::{
        models::auth::OWNER_ID,
        services::providers::{PostgresProviderRegistry, ProbedProviderRegistry},
        storage::{connections::ConnectionMasterKey, database::DatabaseRuntime},
    };

    #[tokio::test]
    async fn reconfiguration_waits_for_admitted_connection_reads() {
        let directory = crate::testing::prepared_directory().await;
        let database = DatabaseRuntime::start(directory.path()).await.unwrap();
        let pool = database.pool();
        let user_id = OWNER_ID;
        let connection = Uuid::new_v4();
        let at = OffsetDateTime::now_utc();
        let repository =
            PostgresConnectionRepository::new(pool.clone(), ConnectionMasterKey::new([7; 32]));
        repository
            .store_connection(CreateConnection {
                user_id,
                connection_id: connection,
                provider_id: "fixture".into(),
                display_name: "Fixture".into(),
                settings: vec![],
                secrets: vec![],
                created_at: at,
            })
            .await
            .unwrap();
        sqlx::query("UPDATE connections SET status = 'ready' WHERE id = $1\n")
            .bind(connection)
            .execute(&pool)
            .await
            .unwrap();
        let sessions = ProcessSessionRegistry::for_scope(pool.clone());
        let providers = ProbedProviderRegistry::new(PostgresProviderRegistry::new(
            pool,
            directory.path().join("providers"),
            directory.path().join("runtime"),
        ));
        let service =
            ConnectionService::new(repository.clone(), sessions.clone(), Arc::new(providers));
        let work = sessions.read(connection).await.unwrap();
        let reconfigure = service.reconfigure_connection(
            user_id,
            ReconfigureConnection {
                connection_id: connection,
                settings: vec![],
                secret_patches: vec![],
                reconfigured_at: at,
            },
        );
        tokio::pin!(reconfigure);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(50), &mut reconfigure)
                .await
                .is_err()
        );
        assert_eq!(
            repository
                .get_connection_summary(connection)
                .await
                .unwrap()
                .unwrap()
                .status,
            ConnectionStatus::Ready
        );
        assert!(sessions.read(Uuid::new_v4()).await.is_ok());
        drop(work);
        assert_eq!(reconfigure.await.unwrap().status, ConnectionStatus::Pending);
        database.shutdown().await.unwrap();
    }
}
