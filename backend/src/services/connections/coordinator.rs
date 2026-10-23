use time::OffsetDateTime;
use trakkin_provider_sdk::control::model::{AuthenticationState, Health};
use uuid::Uuid;

use super::{
    CancelConnectionAuthentication, ConnectionFuture, ConnectionInspection, ConnectionInteraction,
    ConnectionStatus, ContinueConnectionAuthentication, InspectConnection,
    MarkAuthenticationCancelled, MarkConnectionUnavailable, OpenConnection, OpenedConnection,
    PublishConnectionSnapshot, SaveAuthenticationStep, StartConnectionAuthentication,
    StartedConnectionAuthentication, StoredAuthenticationSession, StoredConnection,
};
use crate::{
    adapters::{
        contract::{
            AdapterAuthenticationStep, AdapterCallError, AdapterLauncher, AdapterOperationResult,
            AdapterSession, CancelAdapterAuthentication, ContinueAdapterAuthentication,
            LaunchAdapter, StartAdapterAuthentication,
        },
        sessions::{
            AuthenticationSession, ConnectionSessionRetirementError, ConnectionTransition,
            ProcessSessionRegistry, SessionAdmissionError,
        },
    },
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    models::providers::ProviderDeployment,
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
    AuthenticationNotFound,
    AuthenticationNotActive,
    AuthenticationSessionUnavailable,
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
        user_id: Uuid,
        command: InspectConnection,
    ) -> Result<ConnectionInspection, ConnectionCoordinatorError<L::Error>> {
        let access = self
            .sessions
            .read(command.connection_id)
            .await
            .map_err(ConnectionCoordinatorError::Admission)?;
        self.repository
            .require_ownership(user_id, command.connection_id)
            .await
            .map_err(ConnectionCoordinatorError::Repository)?;
        let stored = self.stored_connection(command.connection_id).await?;
        let deployment = self.connection_deployment(&stored.provider_id).await?;
        let ready = if stored.status == ConnectionStatus::Ready {
            match access
                .ready(
                    &stored.provider_id,
                    deployment,
                    AdapterSession::connection_schema,
                )
                .await
            {
                Ok(schema) => Some(schema),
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
        let (schema, validation) = if let Some((schema, retirement)) = ready {
            let schema = tokio::select! {
                biased;
                () = retirement.cancelled() => return Err(ConnectionCoordinatorError::Admission(SessionAdmissionError::Unavailable)),
                result = schema => adapter_response(result)?,
            };
            (schema, Vec::new())
        } else {
            let mut session = self
                .launch_admitted(&stored.provider_id, deployment, command.process_instance_id)
                .await?;
            self.repository
                .bind_credentials(session.take_session(), &stored, deployment, None);
            let inspection = async {
                let validation =
                    adapter_response(session.validate_connection(stored.configuration()).await)?;
                self.require_deployment(&stored.provider_id, deployment)
                    .await?;
                let schema = adapter_response(session.connection_schema().await)?;
                Ok((schema, validation))
            }
            .await;
            let retirement = session.retire().await;
            let inspection = inspection?;
            retirement.map_err(ConnectionCoordinatorError::Adapter)?;
            inspection
        };
        self.require_deployment(&stored.provider_id, deployment)
            .await?;
        Ok(ConnectionInspection {
            description: schema.description,
            authentication_methods: schema.authentication_methods,
            validation,
            settings: stored.settings,
            configured_secret_keys,
        })
    }

    async fn start_authentication(
        &self,
        user_id: Uuid,
        command: StartConnectionAuthentication,
    ) -> Result<StartedConnectionAuthentication, ConnectionCoordinatorError<L::Error>> {
        let transition = self.transition(command.connection_id).await?;
        self.repository
            .require_ownership(user_id, command.connection_id)
            .await
            .map_err(ConnectionCoordinatorError::Repository)?;
        if let Some(auth) = transition.authentication() {
            if auth.expires_at > OffsetDateTime::now_utc() {
                match self
                    .sessions
                    .require_deployment(&auth.provider_id, auth.deployment)
                    .await
                {
                    Ok(()) if auth.expires_at > OffsetDateTime::now_utc() => {
                        return Err(ConnectionCoordinatorError::ConcurrentSession);
                    }
                    Ok(()) | Err(SessionAdmissionError::Changed) => {}
                    Err(error) => return Err(ConnectionCoordinatorError::Admission(error)),
                }
            }
            transition
                .retire_authentication()
                .await
                .map_err(ConnectionCoordinatorError::Adapter)?;
        }
        let (stored, deployment, mut session) = self
            .launch_stored(command.connection_id, command.process_instance_id)
            .await?;
        let result = async {
            self.require_deployment(&stored.provider_id, deployment)
                .await?;
            adapter_response(
                session
                    .start_authentication(StartAdapterAuthentication {
                        credentials: stored.credentials(),
                        method: command.method.clone(),
                        values: command.values,
                    })
                    .await,
            )
        }
        .await;
        let step = match result {
            Ok(step) => step,
            Err(error) => {
                let _ = session.retire().await;
                return Err(error);
            }
        };
        self.commit_authentication_step(
            &transition,
            AuthenticationSession {
                id: command.authentication_id,
                deployment,
                expires_at: command.expires_at,
                session,
            },
            command.method,
            &step,
            command.started_at,
        )
        .await?;
        Ok(StartedConnectionAuthentication {
            authentication_id: command.authentication_id,
            step,
        })
    }

    async fn continue_authentication(
        &self,
        user_id: Uuid,
        command: ContinueConnectionAuthentication,
    ) -> Result<AdapterAuthenticationStep, ConnectionCoordinatorError<L::Error>> {
        let transition = self.transition(command.connection_id).await?;
        let stored = self
            .load_authentication(
                user_id,
                &transition,
                command.authentication_id,
                command.continued_at,
            )
            .await?;
        let credentials = self
            .stored_connection(command.connection_id)
            .await?
            .credentials();
        let mut auth = self.admit_authentication(&transition, &stored).await?;
        let response = auth
            .session
            .continue_authentication(ContinueAdapterAuthentication {
                credentials,
                authentication_id: stored.provider_authentication_id,
                values: command.values,
            })
            .await;
        let (mut auth, step) =
            Self::resolve_authentication_call(&transition, auth, response).await?;
        auth.expires_at = command.expires_at;
        self.commit_authentication_step(
            &transition,
            auth,
            stored.method,
            &step,
            command.continued_at,
        )
        .await?;
        Ok(step)
    }

    async fn cancel_authentication(
        &self,
        user_id: Uuid,
        command: CancelConnectionAuthentication,
    ) -> Result<(), ConnectionCoordinatorError<L::Error>> {
        let transition = self.transition(command.connection_id).await?;
        let stored = self
            .load_authentication(
                user_id,
                &transition,
                command.authentication_id,
                command.cancelled_at,
            )
            .await?;
        let credentials = self
            .stored_connection(command.connection_id)
            .await?
            .credentials();
        let mut auth = self.admit_authentication(&transition, &stored).await?;
        let response = auth
            .session
            .cancel_authentication(CancelAdapterAuthentication {
                authentication_id: stored.provider_authentication_id,
                credentials,
            })
            .await;
        let (auth, ()) = Self::resolve_authentication_call(&transition, auth, response).await?;
        let saved = async {
            transition
                .require_dispatch()
                .map_err(ConnectionCoordinatorError::Admission)?;
            self.repository
                .mark_authentication_cancelled(MarkAuthenticationCancelled {
                    authentication_id: auth.id,
                    connection_id: transition.connection,
                    expected_deployment: auth.deployment,
                    cancelled_at: command.cancelled_at,
                })
                .await
                .map_err(ConnectionCoordinatorError::Repository)
        }
        .await;
        let retirement = auth.session.retire().await;
        saved?;
        retirement.map_err(ConnectionCoordinatorError::Adapter)?;
        tracing::info!(connection.id = %transition.connection, authentication.id = %auth.id, "connection authentication cancelled");
        Ok(())
    }

    async fn load_authentication(
        &self,
        user_id: Uuid,
        transition: &ConnectionTransition<'_, L::Session>,
        id: Uuid,
        at: OffsetDateTime,
    ) -> Result<StoredAuthenticationSession, ConnectionCoordinatorError<L::Error>> {
        self.repository
            .require_ownership(user_id, transition.connection)
            .await
            .map_err(ConnectionCoordinatorError::Repository)?;
        let stored = self
            .repository
            .load_authentication_session(id)
            .await
            .map_err(ConnectionCoordinatorError::Repository)?
            .filter(|stored| stored.connection_id == transition.connection)
            .ok_or(ConnectionCoordinatorError::AuthenticationNotFound)?;
        if !stored.active || stored.expires_at <= at.max(OffsetDateTime::now_utc()) {
            return Err(ConnectionCoordinatorError::AuthenticationNotActive);
        }
        Ok(stored)
    }

    async fn admit_authentication(
        &self,
        transition: &ConnectionTransition<'_, L::Session>,
        stored: &StoredAuthenticationSession,
    ) -> Result<AuthenticationSession<L::Session>, ConnectionCoordinatorError<L::Error>> {
        let binding = transition
            .authentication()
            .filter(|auth| auth.id == stored.authentication_id)
            .ok_or(ConnectionCoordinatorError::AuthenticationSessionUnavailable)?;
        if let Err(error) = self
            .require_deployment(&binding.provider_id, binding.deployment)
            .await
        {
            if matches!(
                &error,
                ConnectionCoordinatorError::Admission(SessionAdmissionError::Changed)
            ) && let Some(auth) = transition.take_authentication(binding.id)
            {
                let _ = auth.session.retire().await;
            }
            return Err(error);
        }
        if binding.expires_at.min(stored.expires_at) <= OffsetDateTime::now_utc() {
            return Err(ConnectionCoordinatorError::AuthenticationNotActive);
        }
        transition
            .take_authentication(binding.id)
            .ok_or(ConnectionCoordinatorError::AuthenticationSessionUnavailable)
    }

    async fn resolve_authentication_call<T>(
        transition: &ConnectionTransition<'_, L::Session>,
        auth: AuthenticationSession<L::Session>,
        response: Result<AdapterOperationResult<T>, L::Error>,
    ) -> Result<(AuthenticationSession<L::Session>, T), ConnectionCoordinatorError<L::Error>> {
        match response {
            Ok(Ok(value)) => Ok((auth, value)),
            Ok(Err(rejection)) => {
                let _ = Self::install_authentication(transition, auth).await;
                Err(ConnectionCoordinatorError::Rejected(rejection))
            }
            Err(error) => {
                let _ = auth.session.retire().await;
                Err(ConnectionCoordinatorError::Adapter(error))
            }
        }
    }

    async fn commit_authentication_step(
        &self,
        transition: &ConnectionTransition<'_, L::Session>,
        auth: AuthenticationSession<L::Session>,
        method: String,
        step: &AdapterAuthenticationStep,
        updated_at: OffsetDateTime,
    ) -> Result<(), ConnectionCoordinatorError<L::Error>> {
        let completed = matches!(&step.state, AuthenticationState::Completed { .. });
        let saved = async {
            transition
                .require_dispatch()
                .map_err(ConnectionCoordinatorError::Admission)?;
            let ready = if completed {
                self.mark_unavailable(transition.connection, updated_at)
                    .await?;
                transition.take_ready()
            } else {
                None
            };
            let saved = self
                .repository
                .save_authentication_step(SaveAuthenticationStep {
                    expected_deployment: Some(auth.deployment),
                    authentication_id: auth.id,
                    connection_id: transition.connection,
                    method,
                    step: step.clone(),
                    expires_at: auth.expires_at,
                    updated_at,
                })
                .await
                .map_err(ConnectionCoordinatorError::Repository);
            if let Some(ready) = ready {
                Self::retire_after_authentication(transition.connection, "ready", ready).await;
            }
            saved
        }
        .await;
        if let Err(error) = saved {
            let _ = auth.session.retire().await;
            return Err(error);
        }
        tracing::info!(connection.id = %transition.connection, authentication.id = %auth.id, authentication.status = %step.state.name(), "connection authentication advanced");
        if step.state.is_active() {
            Self::install_authentication(transition, auth).await
        } else {
            Self::retire_after_authentication(
                transition.connection,
                "authentication",
                auth.session,
            )
            .await;
            Ok(())
        }
    }

    async fn retire_after_authentication(connection: Uuid, role: &str, session: L::Session) {
        if session.retire().await.is_err() {
            tracing::warn!(connection.id = %connection, process.role = role, "Provider process retirement failed after authentication");
        }
    }

    async fn install_authentication(
        transition: &ConnectionTransition<'_, L::Session>,
        auth: AuthenticationSession<L::Session>,
    ) -> Result<(), ConnectionCoordinatorError<L::Error>> {
        if let Err(rejected) = transition.install_authentication(auth) {
            let _ = rejected.retire().await;
            return Err(ConnectionCoordinatorError::ConcurrentSession);
        }
        Ok(())
    }

    #[tracing::instrument(name = "connection.open", skip_all, fields(connection.id = %transition.connection, discovery.id = %command.discovery_id))]
    pub(crate) async fn open(
        &self,
        transition: &ConnectionTransition<'_, L::Session>,
        command: OpenConnection,
    ) -> Result<OpenedConnection, ConnectionCoordinatorError<L::Error>> {
        let connection_id = transition.connection;
        let result = async {
            let previous = transition.retire_ready().await;
            let auth = transition.retire_authentication().await;
            let replaced_session = previous
                .map_err(ConnectionCoordinatorError::Adapter)?
                .is_some();
            auth.map_err(ConnectionCoordinatorError::Adapter)?;
            let (stored, deployment, mut session) = self
                .launch_stored(connection_id, format!("discovery-{}", command.discovery_id))
                .await?;
            let prepared = async {
                self.require_deployment(&stored.provider_id, deployment)
                    .await?;
                let opened =
                    adapter_response(session.open_connection(stored.configuration()).await)?;
                self.require_deployment(&stored.provider_id, deployment)
                    .await?;
                let discovered = adapter_response(session.discover_sources().await)?;
                let result = OpenedConnection {
                    connection_id,
                    account_count: opened.accounts.len(),
                    source_count: discovered.sources.len(),
                    replaced_session,
                };
                self.require_deployment(&stored.provider_id, deployment)
                    .await?;
                self.repository
                    .publish_connection_snapshot(PublishConnectionSnapshot {
                        connection_id,
                        expected_deployment: Some(deployment),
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
                    if let Err(rejected) =
                        transition.install_ready(stored.provider_id, deployment, session)
                    {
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
        let retirement = transition.retire_all().await;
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

    async fn require_deployment(
        &self,
        provider: &str,
        deployment: ProviderDeployment,
    ) -> Result<(), ConnectionCoordinatorError<L::Error>> {
        self.sessions
            .require_deployment(provider, deployment)
            .await
            .map_err(ConnectionCoordinatorError::Admission)
    }

    async fn launch_stored(
        &self,
        connection_id: Uuid,
        process_instance_id: String,
    ) -> Result<
        (StoredConnection, ProviderDeployment, L::Session),
        ConnectionCoordinatorError<L::Error>,
    > {
        let stored = self.stored_connection(connection_id).await?;
        let deployment = self.connection_deployment(&stored.provider_id).await?;
        let mut session = self
            .launch_admitted(&stored.provider_id, deployment, process_instance_id)
            .await?;
        self.repository
            .bind_credentials(session.take_session(), &stored, deployment, None);
        Ok((stored, deployment, session))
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

    async fn connection_deployment(
        &self,
        provider: &str,
    ) -> Result<ProviderDeployment, ConnectionCoordinatorError<L::Error>> {
        self.sessions
            .active_deployment(provider)
            .await
            .map_err(|error| ConnectionCoordinatorError::Repository(error.into()))?
            .ok_or(ConnectionCoordinatorError::Admission(
                SessionAdmissionError::Unavailable,
            ))
    }

    async fn launch_admitted(
        &self,
        provider: &str,
        deployment: ProviderDeployment,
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
            if session.installation_id() != Some(deployment.artifact_id) {
                return Err(ConnectionCoordinatorError::Admission(
                    SessionAdmissionError::Changed,
                ));
            }
            self.require_deployment(provider, deployment).await?;
            match session
                .health()
                .await
                .map_err(ConnectionCoordinatorError::Adapter)?
            {
                Health::Ready => self.require_deployment(provider, deployment).await,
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
            Self::AuthenticationNotFound => ApplicationError::new(
                ApplicationErrorCode::AuthenticationNotFound,
                "authentication was not found",
            ),
            Self::AuthenticationNotActive => ApplicationError::new(
                ApplicationErrorCode::AuthenticationNotActive,
                "authentication is not active",
            ),
            Self::AuthenticationSessionUnavailable => ApplicationError::new(
                ApplicationErrorCode::AuthenticationSessionUnavailable,
                "authentication process is unavailable",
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

fn interaction_result<T, E: IntoApplicationError>(
    result: Result<T, ConnectionCoordinatorError<E>>,
    operation: &'static str,
    connection: Uuid,
    authentication: Option<Uuid>,
) -> Result<T, ApplicationError> {
    if let Err(ConnectionCoordinatorError::Rejected(error)) = &result {
        tracing::warn!(
            connection.id = %connection,
            authentication.id = authentication.as_ref().map(tracing::field::display),
            provider.operation = operation,
            failure.category = ?error.kind,
            failure.retryable = error.retry.is_retryable(),
            "provider rejected connection operation"
        );
    }
    result.map_err(IntoApplicationError::into_application_error)
}

impl<L> ConnectionInteraction for ConnectionCoordinator<L>
where
    L: AdapterLauncher,
    L::Error: Send + IntoApplicationError,
{
    fn inspect_connection(
        &self,
        user_id: Uuid,
        command: InspectConnection,
    ) -> ConnectionFuture<'_, ConnectionInspection, ApplicationError> {
        Box::pin(async move {
            let connection_id = command.connection_id;
            let result = self.inspect(user_id, command).await;
            interaction_result(result, "InspectConnection", connection_id, None)
        })
    }

    fn start_connection_authentication(
        &self,
        user_id: Uuid,
        command: StartConnectionAuthentication,
    ) -> ConnectionFuture<'_, StartedConnectionAuthentication, ApplicationError> {
        Box::pin(async move {
            let connection_id = command.connection_id;
            let authentication_id = command.authentication_id;
            let result = self.start_authentication(user_id, command).await;
            interaction_result(
                result,
                "StartAuthentication",
                connection_id,
                Some(authentication_id),
            )
        })
    }

    fn continue_connection_authentication(
        &self,
        user_id: Uuid,
        command: ContinueConnectionAuthentication,
    ) -> ConnectionFuture<'_, AdapterAuthenticationStep, ApplicationError> {
        Box::pin(async move {
            let connection_id = command.connection_id;
            let authentication_id = command.authentication_id;
            let result = self.continue_authentication(user_id, command).await;
            interaction_result(
                result,
                "ContinueAuthentication",
                connection_id,
                Some(authentication_id),
            )
        })
    }

    fn cancel_connection_authentication(
        &self,
        user_id: Uuid,
        command: CancelConnectionAuthentication,
    ) -> ConnectionFuture<'_, (), ApplicationError> {
        Box::pin(async move {
            let connection_id = command.connection_id;
            let authentication_id = command.authentication_id;
            let result = self.cancel_authentication(user_id, command).await;
            interaction_result(
                result,
                "CancelAuthentication",
                connection_id,
                Some(authentication_id),
            )
        })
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
