use time::OffsetDateTime;
use trakkin_provider_sdk::{
    common::Failure,
    control::{
        AuthenticationProgress, AuthenticationState, CancelAuthenticationRequest,
        ContinueAuthenticationRequest, Health, StartAuthenticationRequest,
    },
};
use uuid::Uuid;

use crate::{
    adapters::{
        provider::{Answer, ProviderLauncher, ProviderProcess, ProviderProcessError},
        sessions::{
            AuthenticationSession, ConnectionTransition, ProcessSessionRegistry, RetirementError,
            SessionAdmissionError,
        },
    },
    error::{ApplicationError, ApplicationErrorCode},
    models::{
        connections::{
            self, ConnectionInspection, ConnectionStatus, ContinueAuthentication,
            PublishConnection, SaveAuthentication, StartAuthentication, StoredConnection,
        },
        providers::ProviderLaunchResolver,
    },
    services::providers::ProviderStore,
    storage::connections::{ConnectionError, ConnectionStore},
};

/// Runs the providers of connections: inspects, signs in and opens them.
#[derive(Clone)]
pub struct ConnectionCoordinator<R = ProviderStore> {
    store: ConnectionStore,
    launcher: ProviderLauncher<R>,
    sessions: ProcessSessionRegistry,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum CoordinatorError {
    #[error("the provider reported the identity of another process")]
    IdentityMismatch,
    #[error("the connection already has an active operation")]
    ConcurrentSession,
    #[error("the sign-in was not found")]
    AuthenticationNotFound,
    #[error("the sign-in is not active")]
    AuthenticationNotActive,
    #[error("the provider process of the sign-in is gone")]
    AuthenticationSessionUnavailable,
    #[error("the provider refused the request: {0}")]
    Refused(#[from] Failure),
    #[error(transparent)]
    Admission(#[from] SessionAdmissionError),
    #[error(transparent)]
    Retirement(#[from] RetirementError),
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    #[error(transparent)]
    Process(#[from] ProviderProcessError),
    #[error("database operation failed: {0}")]
    Database(#[from] sqlx::Error),
}

type Transition<'a> = ConnectionTransition<'a, ProviderProcess>;
type Authentication = AuthenticationSession<ProviderProcess>;

impl<R: ProviderLaunchResolver> ConnectionCoordinator<R> {
    pub fn new(
        store: ConnectionStore,
        launcher: ProviderLauncher<R>,
        sessions: ProcessSessionRegistry,
    ) -> Self {
        Self {
            store,
            launcher,
            sessions,
        }
    }

    pub async fn inspect(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        process_instance_id: String,
    ) -> Result<ConnectionInspection, ApplicationError> {
        self.inspect_connection(user_id, connection_id, process_instance_id)
            .await
            .map_err(|error| refused("InspectConnection", connection_id, None, error))
    }

    pub async fn start_authentication(
        &self,
        user_id: Uuid,
        command: StartAuthentication,
    ) -> Result<AuthenticationProgress, ApplicationError> {
        let (id, connection_id) = (command.authentication_id, command.connection_id);
        self.start(user_id, command)
            .await
            .map_err(|error| refused("StartAuthentication", connection_id, Some(id), error))
    }

    pub async fn continue_authentication(
        &self,
        user_id: Uuid,
        command: ContinueAuthentication,
    ) -> Result<AuthenticationProgress, ApplicationError> {
        let (id, connection_id) = (command.authentication_id, command.connection_id);
        self.advance(user_id, command)
            .await
            .map_err(|error| refused("ContinueAuthentication", connection_id, Some(id), error))
    }

    pub async fn cancel_authentication(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        authentication_id: Uuid,
    ) -> Result<(), ApplicationError> {
        self.cancel(user_id, connection_id, authentication_id)
            .await
            .map_err(|error| {
                refused(
                    "CancelAuthentication",
                    connection_id,
                    Some(authentication_id),
                    error,
                )
            })
    }

    pub(crate) async fn transition(
        &self,
        connection_id: Uuid,
    ) -> Result<Transition<'_>, CoordinatorError> {
        Ok(self.sessions.transition(connection_id).await?)
    }

    #[tracing::instrument(
        name = "connection.open",
        skip_all,
        fields(connection.id = %transition.connection, discovery.id = %discovery_id)
    )]
    pub(crate) async fn open(
        &self,
        transition: &Transition<'_>,
        discovery_id: Uuid,
    ) -> Result<(), CoordinatorError> {
        let opened = self.replace_ready(transition, discovery_id).await;
        if opened.is_err()
            && let Err(error) = self.mark_unavailable(transition.connection).await
        {
            tracing::warn!(%error, "connection status update failed");
        }
        opened
    }

    pub(crate) async fn stop(&self, transition: &Transition<'_>) -> Result<(), CoordinatorError> {
        let retirement = transition.retire_all().await;
        self.mark_unavailable(transition.connection).await?;
        Ok(retirement?)
    }

    async fn inspect_connection(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        process_instance_id: String,
    ) -> Result<ConnectionInspection, CoordinatorError> {
        let access = self.sessions.read(connection_id).await?;
        self.store.require_ownership(user_id, connection_id).await?;
        let stored = self.stored(connection_id).await?;
        let provider_id = &stored.provider_id;
        let artifact_id = self.artifact(provider_id).await?;
        let ready = match stored.status {
            ConnectionStatus::Ready => {
                match access
                    .ready(provider_id, artifact_id, ProviderProcess::connection_schema)
                    .await
                {
                    Ok(ready) => Some(ready),
                    Err(SessionAdmissionError::Unavailable) => None,
                    Err(error) => return Err(error.into()),
                }
            }
            _ => None,
        };
        let (schema, problems) = match ready {
            Some((schema, retirement)) => {
                let schema = tokio::select! {
                    biased;
                    () = retirement.cancelled() => {
                        return Err(SessionAdmissionError::Unavailable.into());
                    }
                    schema = schema => schema??,
                };
                (schema, Vec::new())
            }
            None => {
                let mut process = self
                    .launch(provider_id, artifact_id, process_instance_id)
                    .await?;
                self.store
                    .bind_credentials(process.take_session(), &stored, artifact_id, None);
                let inspection: Result<_, CoordinatorError> = async {
                    let problems = process
                        .validate_connection(stored.configuration())
                        .await??;
                    self.sessions
                        .require_artifact(provider_id, artifact_id)
                        .await?;
                    Ok((process.connection_schema().await??, problems))
                }
                .await;
                let retirement = process.retire().await;
                let inspection = inspection?;
                retirement?;
                inspection
            }
        };
        self.sessions
            .require_artifact(provider_id, artifact_id)
            .await?;
        Ok(ConnectionInspection {
            fields: schema.fields,
            problems,
            authentication_methods: schema.authentication_methods,
            settings: stored.settings,
            configured_secret_keys: stored
                .secrets
                .into_iter()
                .map(|secret| secret.key)
                .collect(),
        })
    }

    async fn start(
        &self,
        user_id: Uuid,
        command: StartAuthentication,
    ) -> Result<AuthenticationProgress, CoordinatorError> {
        let transition = self.transition(command.connection_id).await?;
        self.store
            .require_ownership(user_id, command.connection_id)
            .await?;
        self.retire_replaceable_authentication(&transition).await?;
        let (stored, artifact_id, mut process) = self
            .launch_stored(command.connection_id, command.process_instance_id)
            .await?;
        let started: Result<_, CoordinatorError> = async {
            self.sessions
                .require_artifact(&stored.provider_id, artifact_id)
                .await?;
            Ok(process
                .start_authentication(StartAuthenticationRequest {
                    credentials: stored.credentials(),
                    method: command.method.clone(),
                    values: command.values,
                })
                .await??)
        }
        .await;
        let progress = match started {
            Ok(progress) => progress,
            Err(error) => {
                retire(process, transition.connection, "authentication").await;
                return Err(error);
            }
        };
        let authentication = Authentication {
            id: command.authentication_id,
            artifact: artifact_id,
            expires_at: command.expires_at,
            session: process,
        };
        self.save_progress(&transition, authentication, command.method, &progress)
            .await?;
        Ok(progress)
    }

    async fn advance(
        &self,
        user_id: Uuid,
        command: ContinueAuthentication,
    ) -> Result<AuthenticationProgress, CoordinatorError> {
        let transition = self.transition(command.connection_id).await?;
        let stored = self
            .active_authentication(user_id, &transition, command.authentication_id)
            .await?;
        let credentials = self.stored(command.connection_id).await?.credentials();
        let mut authentication = self.take_authentication(&transition, &stored).await?;
        let answer = authentication
            .session
            .continue_authentication(ContinueAuthenticationRequest {
                credentials,
                authentication_id: stored.provider_authentication_id,
                values: command.values,
            })
            .await;
        let (mut authentication, progress) =
            keep_answered(&transition, authentication, answer).await?;
        authentication.expires_at = command.expires_at;
        self.save_progress(&transition, authentication, stored.method, &progress)
            .await?;
        Ok(progress)
    }

    async fn cancel(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
        authentication_id: Uuid,
    ) -> Result<(), CoordinatorError> {
        let transition = self.transition(connection_id).await?;
        let stored = self
            .active_authentication(user_id, &transition, authentication_id)
            .await?;
        let credentials = self.stored(connection_id).await?.credentials();
        let mut authentication = self.take_authentication(&transition, &stored).await?;
        let answer = authentication
            .session
            .cancel_authentication(CancelAuthenticationRequest {
                authentication_id: stored.provider_authentication_id,
                credentials,
            })
            .await;
        let (authentication, ()) = keep_answered(&transition, authentication, answer).await?;
        let saved: Result<(), CoordinatorError> = async {
            transition.require_dispatch()?;
            self.store
                .cancel_authentication(authentication.id, connection_id, authentication.artifact)
                .await?;
            Ok(())
        }
        .await;
        let retirement = authentication.session.retire().await;
        saved?;
        retirement?;
        tracing::info!(
            connection.id = %connection_id,
            authentication.id = %authentication.id,
            "connection sign-in cancelled"
        );
        Ok(())
    }

    /// Makes room for a new sign-in, unless another one is still going on.
    async fn retire_replaceable_authentication(
        &self,
        transition: &Transition<'_>,
    ) -> Result<(), CoordinatorError> {
        let Some(binding) = transition.authentication() else {
            return Ok(());
        };
        if binding.expires_at > OffsetDateTime::now_utc() {
            match self
                .sessions
                .require_artifact(&binding.provider_id, binding.artifact)
                .await
            {
                Ok(()) if binding.expires_at > OffsetDateTime::now_utc() => {
                    return Err(CoordinatorError::ConcurrentSession);
                }
                Ok(()) | Err(SessionAdmissionError::Changed) => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(transition.retire_authentication().await?)
    }

    async fn active_authentication(
        &self,
        user_id: Uuid,
        transition: &Transition<'_>,
        authentication_id: Uuid,
    ) -> Result<connections::AuthenticationSession, CoordinatorError> {
        self.store
            .require_ownership(user_id, transition.connection)
            .await?;
        let stored = self
            .store
            .authentication(authentication_id)
            .await?
            .filter(|stored| stored.connection_id == transition.connection)
            .ok_or(CoordinatorError::AuthenticationNotFound)?;
        if !stored.active || stored.expires_at <= OffsetDateTime::now_utc() {
            return Err(CoordinatorError::AuthenticationNotActive);
        }
        Ok(stored)
    }

    async fn take_authentication(
        &self,
        transition: &Transition<'_>,
        stored: &connections::AuthenticationSession,
    ) -> Result<Authentication, CoordinatorError> {
        let binding = transition
            .authentication()
            .filter(|binding| binding.id == stored.id)
            .ok_or(CoordinatorError::AuthenticationSessionUnavailable)?;
        if let Err(error) = self
            .sessions
            .require_artifact(&binding.provider_id, binding.artifact)
            .await
        {
            if matches!(error, SessionAdmissionError::Changed)
                && let Some(authentication) = transition.take_authentication(binding.id)
            {
                retire(
                    authentication.session,
                    transition.connection,
                    "authentication",
                )
                .await;
            }
            return Err(error.into());
        }
        if binding.expires_at.min(stored.expires_at) <= OffsetDateTime::now_utc() {
            return Err(CoordinatorError::AuthenticationNotActive);
        }
        transition
            .take_authentication(binding.id)
            .ok_or(CoordinatorError::AuthenticationSessionUnavailable)
    }

    async fn save_progress(
        &self,
        transition: &Transition<'_>,
        authentication: Authentication,
        method: String,
        progress: &AuthenticationProgress,
    ) -> Result<(), CoordinatorError> {
        let connection_id = transition.connection;
        let saved: Result<(), CoordinatorError> = async {
            transition.require_dispatch()?;
            let mut ready = None;
            if matches!(progress.state, AuthenticationState::Completed { .. }) {
                self.mark_unavailable(connection_id).await?;
                ready = transition.take_ready();
            }
            let saved = self
                .store
                .save_authentication(SaveAuthentication {
                    authentication_id: authentication.id,
                    connection_id,
                    expected_artifact: Some(authentication.artifact),
                    method,
                    progress: progress.clone(),
                    expires_at: authentication.expires_at,
                })
                .await;
            if let Some(ready) = ready {
                retire(ready, connection_id, "ready").await;
            }
            Ok(saved?)
        }
        .await;
        if let Err(error) = saved {
            retire(authentication.session, connection_id, "authentication").await;
            return Err(error);
        }
        tracing::info!(
            connection.id = %connection_id,
            authentication.id = %authentication.id,
            authentication.status = progress.state.name(),
            "connection sign-in advanced"
        );
        if progress.state.is_active() {
            return keep(transition, authentication).await;
        }
        retire(authentication.session, connection_id, "authentication").await;
        Ok(())
    }

    async fn replace_ready(
        &self,
        transition: &Transition<'_>,
        discovery_id: Uuid,
    ) -> Result<(), CoordinatorError> {
        let connection_id = transition.connection;
        let previous = transition.retire_ready().await;
        let authentication = transition.retire_authentication().await;
        let replaced = previous?.is_some();
        authentication?;
        let (stored, artifact_id, mut process) = self
            .launch_stored(connection_id, format!("discovery-{discovery_id}"))
            .await?;
        let published: Result<(usize, usize), CoordinatorError> = async {
            let provider_id = &stored.provider_id;
            self.sessions
                .require_artifact(provider_id, artifact_id)
                .await?;
            let opened = process.open_connection(stored.configuration()).await??;
            self.sessions
                .require_artifact(provider_id, artifact_id)
                .await?;
            let discovered = process.discover_libraries().await??;
            self.sessions
                .require_artifact(provider_id, artifact_id)
                .await?;
            let counts = (opened.accounts.len(), discovered.libraries.len());
            self.store
                .publish(PublishConnection {
                    connection_id,
                    expected_artifact: Some(artifact_id),
                    discovery_id: Some(discovery_id),
                    opened,
                    discovered,
                })
                .await?;
            Ok(counts)
        }
        .await;
        let (account_count, library_count) = match published {
            Ok(counts) => counts,
            Err(error) => {
                retire(process, connection_id, "ready").await;
                return Err(error);
            }
        };
        if let Err(process) = transition.install_ready(stored.provider_id, artifact_id, process) {
            retire(process, connection_id, "ready").await;
            return Err(CoordinatorError::ConcurrentSession);
        }
        tracing::info!(
            event.name = "connection.opened",
            account.count = account_count,
            library.count = library_count,
            session.replaced = replaced,
            "connection opened"
        );
        Ok(())
    }

    async fn mark_unavailable(&self, connection_id: Uuid) -> Result<(), CoordinatorError> {
        self.store.mark_unavailable(connection_id).await?;
        tracing::warn!(
            event.name = "connection.unavailable",
            connection.id = %connection_id,
            "provider connection became unavailable"
        );
        Ok(())
    }

    async fn stored(&self, connection_id: Uuid) -> Result<StoredConnection, CoordinatorError> {
        let stored = self.store.stored(connection_id).await?;
        Ok(stored.ok_or(ConnectionError::NotFound)?)
    }

    async fn artifact(&self, provider_id: &str) -> Result<Uuid, CoordinatorError> {
        let artifact_id = self.sessions.active_artifact(provider_id).await?;
        Ok(artifact_id.ok_or(SessionAdmissionError::Unavailable)?)
    }

    async fn launch_stored(
        &self,
        connection_id: Uuid,
        process_instance_id: String,
    ) -> Result<(StoredConnection, Uuid, ProviderProcess), CoordinatorError> {
        let stored = self.stored(connection_id).await?;
        let artifact_id = self.artifact(&stored.provider_id).await?;
        let mut process = self
            .launch(&stored.provider_id, artifact_id, process_instance_id)
            .await?;
        self.store
            .bind_credentials(process.take_session(), &stored, artifact_id, None);
        Ok((stored, artifact_id, process))
    }

    async fn launch(
        &self,
        provider_id: &str,
        artifact_id: Uuid,
        process_instance_id: String,
    ) -> Result<ProviderProcess, CoordinatorError> {
        let mut process = self
            .launcher
            .launch(provider_id, process_instance_id.clone())
            .await?;
        let admitted: Result<(), CoordinatorError> = async {
            let identity = process.identity();
            if identity.provider_id != provider_id
                || identity.process_instance_id != process_instance_id
            {
                return Err(CoordinatorError::IdentityMismatch);
            }
            if process.artifact_id() != artifact_id {
                return Err(SessionAdmissionError::Changed.into());
            }
            self.sessions
                .require_artifact(provider_id, artifact_id)
                .await?;
            match process.health().await? {
                Health::Ready => {}
                Health::Degraded(failure) | Health::NotReady(failure) => {
                    return Err(failure.into());
                }
            }
            self.sessions
                .require_artifact(provider_id, artifact_id)
                .await?;
            Ok(())
        }
        .await;
        if let Err(error) = admitted {
            if let Err(error) = process.retire().await {
                tracing::warn!(provider.id = provider_id, %error, "provider retirement failed");
            }
            return Err(error);
        }
        Ok(process)
    }
}

impl From<CoordinatorError> for ApplicationError {
    fn from(error: CoordinatorError) -> Self {
        match error {
            CoordinatorError::IdentityMismatch => {
                tracing::error!(%error, "provider launch failed");
                Self::internal("The provider couldn't complete the request.")
            }
            CoordinatorError::ConcurrentSession => Self::new(
                ApplicationErrorCode::ConnectionBusy,
                "Someone is already signing in to this connection. Try again later.",
            ),
            CoordinatorError::AuthenticationNotFound => Self::new(
                ApplicationErrorCode::AuthenticationNotFound,
                "This sign-in doesn't exist any more. Start again.",
            ),
            CoordinatorError::AuthenticationNotActive => Self::new(
                ApplicationErrorCode::AuthenticationNotActive,
                "This sign-in has ended. Start again.",
            ),
            CoordinatorError::AuthenticationSessionUnavailable => Self::new(
                ApplicationErrorCode::AuthenticationSessionUnavailable,
                "The provider stopped during the sign-in. Start again.",
            ),
            CoordinatorError::Refused(failure) => failure.into(),
            CoordinatorError::Admission(error) => error.into(),
            CoordinatorError::Retirement(error) => error.into(),
            CoordinatorError::Connection(error) => error.into(),
            CoordinatorError::Process(error) => error.into(),
            CoordinatorError::Database(error) => error.into(),
        }
    }
}

/// What a connection shows after a failed discovery. Only the provider's own words are specific.
pub(super) fn discovery_failure(error: CoordinatorError) -> ApplicationError {
    match error {
        CoordinatorError::Refused(failure) => failure.into(),
        CoordinatorError::Process(error) => error.into(),
        error => {
            tracing::warn!(%error, "library discovery failed");
            ApplicationError::internal(
                "Trakkin couldn't find the libraries of this connection. Check it and try again.",
            )
        }
    }
}

fn refused(
    operation: &'static str,
    connection_id: Uuid,
    authentication_id: Option<Uuid>,
    error: CoordinatorError,
) -> ApplicationError {
    if let CoordinatorError::Refused(failure) = &error {
        tracing::warn!(
            connection.id = %connection_id,
            authentication.id = authentication_id.as_ref().map(tracing::field::display),
            provider.operation = operation,
            failure.kind = ?failure.kind,
            failure.retryable = failure.retry.is_retryable(),
            "provider refused a request"
        );
    }
    error.into()
}

/// Keeps the sign-in open if the provider only refused a step, and ends it if the call failed.
async fn keep_answered<T>(
    transition: &Transition<'_>,
    authentication: Authentication,
    answer: Answer<T>,
) -> Result<(Authentication, T), CoordinatorError> {
    match answer {
        Ok(Ok(value)) => Ok((authentication, value)),
        Ok(Err(failure)) => {
            let _ = keep(transition, authentication).await;
            Err(failure.into())
        }
        Err(error) => {
            retire(
                authentication.session,
                transition.connection,
                "authentication",
            )
            .await;
            Err(error.into())
        }
    }
}

async fn keep(
    transition: &Transition<'_>,
    authentication: Authentication,
) -> Result<(), CoordinatorError> {
    if let Err(process) = transition.install_authentication(authentication) {
        retire(process, transition.connection, "authentication").await;
        return Err(CoordinatorError::ConcurrentSession);
    }
    Ok(())
}

async fn retire(process: ProviderProcess, connection_id: Uuid, role: &'static str) {
    if let Err(error) = process.retire().await {
        tracing::warn!(
            connection.id = %connection_id,
            process.role = role,
            %error,
            "provider retirement failed"
        );
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use trakkin_provider_sdk::common::{FailureKind, FailureRetryAdvice, FieldProblem};

    use super::*;

    #[test]
    fn a_refusal_keeps_what_the_provider_said_and_a_transport_failure_stays_private() {
        let refusal = || {
            CoordinatorError::Refused(Failure {
                kind: FailureKind::RateLimited,
                code: "remote_rate_limit".into(),
                message: "provider request limit reached".into(),
                retry: FailureRetryAdvice::retry_after(Duration::from_secs(30)),
                field_problems: vec![FieldProblem {
                    path: "account".into(),
                    code: "temporarily_limited".into(),
                    message: "account is temporarily limited".into(),
                }],
            })
        };
        let error = ApplicationError::from(refusal());
        assert_eq!(error.code, ApplicationErrorCode::ProviderRateLimited);
        assert_eq!(error.provider_code(), Some("remote_rate_limit"));
        assert_eq!(error.field_problems.len(), 1);
        assert!(error.retry().is_some_and(|retry| retry.retryable));
        let discovery = discovery_failure(refusal());
        assert_eq!(discovery.message, "provider request limit reached");

        let status = tonic::Status::internal("private transport detail");
        let transport = CoordinatorError::Process(ProviderProcessError::Rpc(status));
        let error = ApplicationError::from(transport);
        assert_eq!(error.code, ApplicationErrorCode::Internal);
        assert!(!error.message.contains("private"));
    }
}
