use time::OffsetDateTime;
use trakkin_provider_sdk::control::model::Health;
use uuid::Uuid;

use super::{
    ConnectionInspection, ConnectionStatus, InspectConnection, MarkConnectionUnavailable,
    OpenConnection, OpenedConnection, PublishConnectionSnapshot, StoredConnection,
};
use crate::{
    adapters::{
        contract::{AdapterCallError, AdapterLauncher, AdapterSession, LaunchAdapter},
        sessions::{
            ConnectionSessionRetirementError, ConnectionTransition, ProcessSessionRegistry,
            SessionAdmissionError,
        },
    },
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    storage::connections::{ConnectionPersistenceError, PostgresConnectionRepository},
};

pub struct ConnectionCoordinator<L: AdapterLauncher> {
    repository: PostgresConnectionRepository,
    launcher: L,
    sessions: ProcessSessionRegistry<L::Session>,
}

#[derive(Debug)]
pub(crate) enum ConnectionCoordinatorError<AdapterError> {
    ConnectionNotFound,
    AdapterIdentityMismatch,
    Admission(SessionAdmissionError),
    Retirement(ConnectionSessionRetirementError),
    AdapterNotReady(AdapterCallError),
    Rejected(AdapterCallError),
    ConcurrentSession,
    Repository(ConnectionPersistenceError),
    Adapter(AdapterError),
}

pub(super) fn discovery_failure_message<AdapterError>(
    error: ConnectionCoordinatorError<AdapterError>,
) -> String {
    match error {
        ConnectionCoordinatorError::Rejected(error)
        | ConnectionCoordinatorError::AdapterNotReady(error) => error.message,
        _ => "Sources could not be discovered. Check the connection and try again.".to_owned(),
    }
}

impl<L: AdapterLauncher> ConnectionCoordinator<L> {
    pub fn new(
        repository: PostgresConnectionRepository,
        launcher: L,
        sessions: ProcessSessionRegistry<L::Session>,
    ) -> Self {
        Self {
            repository,
            launcher,
            sessions,
        }
    }

    pub(crate) async fn transition(
        &self,
        connection: Uuid,
    ) -> Result<ConnectionTransition<'_, L::Session>, ConnectionCoordinatorError<L::Error>> {
        self.sessions
            .transition(connection)
            .await
            .map_err(ConnectionCoordinatorError::Admission)
    }

    async fn inspect(
        &self,
        command: InspectConnection,
    ) -> Result<ConnectionInspection, ConnectionCoordinatorError<L::Error>> {
        let access = self
            .sessions
            .read(command.connection_id)
            .await
            .map_err(ConnectionCoordinatorError::Admission)?;
        let stored = self.stored_connection(command.connection_id).await?;
        let ready = if stored.status == ConnectionStatus::Ready {
            match access.ready(AdapterSession::describe_connection) {
                Ok(description) => Some(description),
                Err(SessionAdmissionError::Unavailable) => None,
                Err(error) => return Err(ConnectionCoordinatorError::Admission(error)),
            }
        } else {
            None
        };
        let configured_secret_keys = stored
            .secrets
            .iter()
            .map(|secret| secret.key.clone())
            .collect();
        let (description, validation) = if let Some((description, retirement)) = ready {
            let description = tokio::select! {
                biased;
                () = retirement.cancelled() => return Err(ConnectionCoordinatorError::Admission(SessionAdmissionError::Unavailable)),
                result = description => adapter_response(result)?,
            };
            (description, Vec::new())
        } else {
            let mut session = self
                .launch_admitted(&stored.provider_id, command.process_instance_id)
                .await?;
            self.repository
                .bind_credentials(session.take_session(), &stored);
            let inspection = async {
                let validation =
                    adapter_response(session.validate_connection(stored.configuration()).await)?;
                let description = adapter_response(session.describe_connection().await)?;
                Ok((description, validation))
            }
            .await;
            let retirement = session.retire().await;
            let inspection = inspection?;
            retirement.map_err(ConnectionCoordinatorError::Adapter)?;
            inspection
        };
        Ok(ConnectionInspection {
            description,
            validation,
            settings: stored.settings,
            configured_secret_keys,
        })
    }

    #[tracing::instrument(name = "connection.open", skip_all, fields(connection.id = %transition.connection, discovery.id = %command.discovery_id))]
    pub(crate) async fn open(
        &self,
        transition: &ConnectionTransition<'_, L::Session>,
        command: OpenConnection,
    ) -> Result<OpenedConnection, ConnectionCoordinatorError<L::Error>> {
        let connection_id = transition.connection;
        let result = async {
            let replaced_session = transition
                .retire_ready()
                .await
                .map_err(ConnectionCoordinatorError::Adapter)?
                .is_some();
            let (stored, mut session) = self
                .launch_stored(connection_id, format!("discovery-{}", command.discovery_id))
                .await?;
            let prepared = async {
                let opened =
                    adapter_response(session.open_connection(stored.configuration()).await)?;
                let discovered = adapter_response(session.discover_sources().await)?;
                let result = OpenedConnection {
                    connection_id,
                    account_count: opened.accounts.len(),
                    source_count: discovered.sources.len(),
                    replaced_session,
                };
                self.repository
                    .publish_connection_snapshot(PublishConnectionSnapshot {
                        connection_id,
                        discovery_id: Some(command.discovery_id),
                        opened,
                        discovered,
                        published_at: command.opened_at,
                    })
                    .await
                    .map_err(ConnectionCoordinatorError::Repository)?;
                Ok(result)
            }
            .await;
            match prepared {
                Ok(result) => {
                    if let Err(rejected) = transition.install_ready(session) {
                        let _ = rejected.retire().await;
                        return Err(ConnectionCoordinatorError::ConcurrentSession);
                    }
                    tracing::info!(
                        event.name = "connection.opened",
                        account_count = result.account_count,
                        source_count = result.source_count,
                        replaced_session,
                        "connection opened"
                    );
                    Ok(result)
                }
                Err(error) => {
                    let _ = session.retire().await;
                    Err(error)
                }
            }
        }
        .await;
        if result.is_err() {
            let _ = self
                .mark_unavailable(connection_id, command.opened_at)
                .await;
        }
        result
    }

    pub(crate) async fn stop(
        &self,
        transition: &ConnectionTransition<'_, L::Session>,
        stopped_at: OffsetDateTime,
    ) -> Result<(), ConnectionCoordinatorError<L::Error>> {
        let retirement = transition.retire().await;
        self.mark_unavailable(transition.connection, stopped_at)
            .await?;
        retirement.map_err(ConnectionCoordinatorError::Retirement)
    }

    async fn mark_unavailable(
        &self,
        connection_id: Uuid,
        updated_at: OffsetDateTime,
    ) -> Result<(), ConnectionCoordinatorError<L::Error>> {
        self.repository
            .mark_connection_unavailable(MarkConnectionUnavailable {
                connection_id,
                updated_at,
            })
            .await
            .map_err(ConnectionCoordinatorError::Repository)?;
        tracing::warn!(event.name = "connection.unavailable", connection.id = %connection_id, "Provider connection became unavailable");
        Ok(())
    }

    async fn launch_stored(
        &self,
        connection_id: Uuid,
        process_instance_id: String,
    ) -> Result<(StoredConnection, L::Session), ConnectionCoordinatorError<L::Error>> {
        let stored = self.stored_connection(connection_id).await?;
        let mut session = self
            .launch_admitted(&stored.provider_id, process_instance_id)
            .await?;
        self.repository
            .bind_credentials(session.take_session(), &stored);
        Ok((stored, session))
    }

    async fn stored_connection(
        &self,
        connection: Uuid,
    ) -> Result<StoredConnection, ConnectionCoordinatorError<L::Error>> {
        self.repository
            .load_connection(connection)
            .await
            .map_err(ConnectionCoordinatorError::Repository)?
            .ok_or(ConnectionCoordinatorError::ConnectionNotFound)
    }

    async fn launch_admitted(
        &self,
        provider: &str,
        process_instance_id: String,
    ) -> Result<L::Session, ConnectionCoordinatorError<L::Error>> {
        let mut session = self
            .launcher
            .launch(LaunchAdapter {
                provider_id: provider.to_owned(),
                process_instance_id: process_instance_id.clone(),
            })
            .await
            .map_err(ConnectionCoordinatorError::Adapter)?;
        let admitted = async {
            if session.identity().provider_id != provider
                || session.identity().process_instance_id != process_instance_id
            {
                return Err(ConnectionCoordinatorError::AdapterIdentityMismatch);
            }
            match session
                .health()
                .await
                .map_err(ConnectionCoordinatorError::Adapter)?
            {
                Health::Ready => Ok(()),
                Health::Degraded(failure) | Health::NotReady(failure) => {
                    Err(ConnectionCoordinatorError::AdapterNotReady(failure))
                }
            }
        }
        .await;
        if let Err(error) = admitted {
            let _ = session.retire().await;
            return Err(error);
        }
        Ok(session)
    }
}

impl<L> ConnectionCoordinator<L>
where
    L: AdapterLauncher,
    L::Error: IntoApplicationError,
{
    pub async fn inspect_connection(
        &self,
        command: InspectConnection,
    ) -> Result<ConnectionInspection, ApplicationError> {
        let connection = command.connection_id;
        let result = self.inspect(command).await;
        if let Err(ConnectionCoordinatorError::Rejected(error)) = &result {
            tracing::warn!(
                connection.id = %connection,
                failure.category = ?error.kind,
                failure.retryable = error.retry.is_retryable(),
                "provider rejected the connection inspection"
            );
        }
        result.map_err(IntoApplicationError::into_application_error)
    }
}

fn adapter_response<T, E>(
    result: Result<Result<T, AdapterCallError>, E>,
) -> Result<T, ConnectionCoordinatorError<E>> {
    result
        .map_err(ConnectionCoordinatorError::Adapter)?
        .map_err(ConnectionCoordinatorError::Rejected)
}

impl<AdapterError> IntoApplicationError for ConnectionCoordinatorError<AdapterError>
where
    AdapterError: IntoApplicationError,
{
    fn into_application_error(self) -> ApplicationError {
        match self {
            Self::ConnectionNotFound => ApplicationError::new(
                ApplicationErrorCode::ConnectionNotFound,
                "connection was not found",
            ),
            Self::AdapterNotReady(error) | Self::Rejected(error) => error.into_application_error(),
            Self::ConcurrentSession => ApplicationError::new(
                ApplicationErrorCode::ConnectionBusy,
                "connection already has an active operation",
            ),
            Self::Admission(error) => error.into_application_error(),
            Self::Retirement(error) => error.into_application_error(),
            Self::Repository(error) => error.into_application_error(),
            Self::Adapter(error) => error.into_application_error(),
            Self::AdapterIdentityMismatch => {
                ApplicationError::internal("connection adapter operation failed")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use trakkin_provider_sdk::common::FailureRetryAdvice;

    use super::*;
    use crate::adapters::contract::{AdapterFailureCategory, AdapterFieldProblem};

    #[test]
    fn provider_rejection_preserves_public_details() {
        let rejection = AdapterCallError {
            kind: AdapterFailureCategory::RateLimited,
            code: "remote_rate_limit".to_owned(),
            message: "provider request limit reached".to_owned(),
            retry: FailureRetryAdvice::retry_after(std::time::Duration::from_secs(30)),
            field_problems: vec![AdapterFieldProblem {
                path: "account".to_owned(),
                code: "temporarily_limited".to_owned(),
                message: "account is temporarily limited".to_owned(),
            }],
        };

        let error =
            ConnectionCoordinatorError::<crate::adapters::provider::AdapterProcessError>::Rejected(
                rejection,
            )
            .into_application_error();

        assert_eq!(error.code, ApplicationErrorCode::ProviderRateLimited);
        assert_eq!(error.provider_code(), Some("remote_rate_limit"));
        assert_eq!(error.field_problems.len(), 1);
        assert!(error.retry().is_some_and(|retry| retry.retryable));
    }

    #[test]
    fn discovery_preserves_safe_provider_rejection() {
        let rejection = AdapterCallError {
            kind: AdapterFailureCategory::Authentication,
            code: "remote_authentication_failed".to_owned(),
            message: "remote authentication failed".to_owned(),
            retry: FailureRetryAdvice::NotRetryable,
            field_problems: Vec::new(),
        };

        let failure =
            discovery_failure_message(ConnectionCoordinatorError::<()>::Rejected(rejection));

        assert_eq!(failure, "remote authentication failed");
    }

    #[test]
    fn transport_failure_keeps_cause_private() {
        let error = ConnectionCoordinatorError::Adapter(
            crate::adapters::provider::AdapterProcessError::Rpc(tonic::Status::internal(
                "private transport detail",
            )),
        )
        .into_application_error();

        assert_eq!(error.code, ApplicationErrorCode::Internal);
        assert_eq!(error.message, "connection adapter operation failed");
    }
}
