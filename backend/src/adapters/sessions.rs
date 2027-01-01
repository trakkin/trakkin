use std::{
    collections::{HashMap, hash_map::Entry},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use futures_util::{StreamExt, stream};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::{
    OwnedRwLockReadGuard, OwnedRwLockWriteGuard, OwnedSemaphorePermit, RwLock, Semaphore,
};
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use super::provider::{ProviderProcess, ProviderProcessError, Retirement, library::LibraryTarget};
use crate::error::{ApplicationError, ApplicationErrorCode};

const MAX_CONCURRENT_RETIREMENTS: usize = 4;
const RETIREMENT_TIMEOUT: Duration = Duration::from_secs(20);
const ADMISSION_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_CONCURRENT_SYNC_CALLS: usize = 4;

/// The running provider processes, at most one ready and one signing in for each connection.
pub struct ProcessSessionRegistry<S = ProviderProcess> {
    state: Arc<Mutex<Sessions<S>>>,
    shutdown: CancellationToken,
    pool: Option<PgPool>,
}

struct Sessions<S> {
    ready: HashMap<Uuid, ReadySession<S>>,
    authentication: HashMap<Uuid, AuthenticationSession<S>>,
    access: HashMap<Uuid, Weak<ConnectionAccess>>,
}

struct ConnectionAccess {
    lifecycle: Arc<RwLock<()>>,
    sync_calls: Arc<Semaphore>,
}

pub(crate) struct ConnectionRead<'a, S> {
    registry: &'a ProcessSessionRegistry<S>,
    connection: Uuid,
    _lifecycle: OwnedRwLockReadGuard<()>,
    _access: Arc<ConnectionAccess>,
    _permit: Option<OwnedSemaphorePermit>,
}

struct ReadySession<S> {
    provider: String,
    artifact: Uuid,
    retirement: DropGuard,
    session: S,
}

pub(crate) struct AuthenticationSession<S> {
    pub id: Uuid,
    pub artifact: Uuid,
    pub expires_at: OffsetDateTime,
    pub session: S,
}

pub(crate) struct AuthenticationBinding {
    pub id: Uuid,
    pub provider_id: String,
    pub artifact: Uuid,
    pub expires_at: OffsetDateTime,
}

pub(crate) struct ConnectionTransition<'a, S> {
    registry: &'a ProcessSessionRegistry<S>,
    pub connection: Uuid,
    _lifecycle: OwnedRwLockWriteGuard<()>,
    _access: Arc<ConnectionAccess>,
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
pub enum SessionAdmissionError {
    #[error("connection is unavailable")]
    Unavailable,
    #[error("provider release changed")]
    Changed,
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
#[error("one or more provider processes could not be stopped")]
pub struct RetirementError;

impl<S> Clone for ProcessSessionRegistry<S> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
            shutdown: self.shutdown.clone(),
            pool: self.pool.clone(),
        }
    }
}

impl<S> Default for ProcessSessionRegistry<S> {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(Sessions {
                ready: HashMap::new(),
                authentication: HashMap::new(),
                access: HashMap::new(),
            })),
            shutdown: CancellationToken::new(),
            pool: None,
        }
    }
}

impl<S> ProcessSessionRegistry<S> {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool: Some(pool),
            ..Self::default()
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, Sessions<S>> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn access(&self, connection: Uuid) -> Arc<ConnectionAccess> {
        let mut state = self.state();
        state.access.retain(|_, access| access.strong_count() > 0);
        if let Some(access) = state.access.get(&connection).and_then(Weak::upgrade) {
            return access;
        }
        let access = Arc::new(ConnectionAccess {
            lifecycle: Arc::new(RwLock::new(())),
            sync_calls: Arc::new(Semaphore::new(MAX_CONCURRENT_SYNC_CALLS)),
        });
        state.access.insert(connection, Arc::downgrade(&access));
        access
    }

    pub(crate) async fn read(
        &self,
        connection: Uuid,
    ) -> Result<ConnectionRead<'_, S>, SessionAdmissionError> {
        self.admit_read(connection, false).await
    }

    pub(crate) async fn read_sync(
        &self,
        connection: Uuid,
    ) -> Result<ConnectionRead<'_, S>, SessionAdmissionError> {
        self.admit_read(connection, true).await
    }

    async fn admit_read(
        &self,
        connection: Uuid,
        sync: bool,
    ) -> Result<ConnectionRead<'_, S>, SessionAdmissionError> {
        let admission = async {
            let access = self.access(connection);
            let permit = if sync {
                Some(
                    access
                        .sync_calls
                        .clone()
                        .acquire_owned()
                        .await
                        .expect("the semaphore is never closed"),
                )
            } else {
                None
            };
            let lifecycle = access.lifecycle.clone().read_owned().await;
            ConnectionRead {
                registry: self,
                connection,
                _lifecycle: lifecycle,
                _access: access,
                _permit: permit,
            }
        };
        tokio::select! {
            biased;
            () = self.shutdown.cancelled() => Err(SessionAdmissionError::Unavailable),
            result = tokio::time::timeout(ADMISSION_TIMEOUT, admission) =>
                result.map_err(|_| SessionAdmissionError::Unavailable),
        }
    }

    pub(crate) async fn transition(
        &self,
        connection: Uuid,
    ) -> Result<ConnectionTransition<'_, S>, SessionAdmissionError> {
        let access = self.access(connection);
        let lifecycle = tokio::select! {
            biased;
            () = self.shutdown.cancelled() => return Err(SessionAdmissionError::Unavailable),
            lifecycle = access.lifecycle.clone().write_owned() => lifecycle,
        };
        Ok(ConnectionTransition {
            registry: self,
            connection,
            _lifecycle: lifecycle,
            _access: access,
        })
    }

    pub async fn active_artifact(&self, provider: &str) -> Result<Option<Uuid>, sqlx::Error> {
        if self.shutdown.is_cancelled() {
            return Ok(None);
        }
        let Some(pool) = &self.pool else {
            return Ok(None);
        };
        let artifact = sqlx::query_scalar(
            r#"
SELECT provider.artifact_id
FROM providers provider
JOIN provider_sources source ON source.id = provider.source_id
WHERE
    provider.provider_id = $1
    AND source.revoked_at IS NULL
    AND NOT source.restore_quarantined
"#,
        )
        .bind(provider)
        .fetch_optional(pool)
        .await?;
        Ok(artifact.filter(|_| !self.shutdown.is_cancelled()))
    }

    pub(crate) async fn require_artifact(
        &self,
        provider: &str,
        expected: Uuid,
    ) -> Result<(), SessionAdmissionError> {
        match tokio::time::timeout(ADMISSION_TIMEOUT, self.active_artifact(provider)).await {
            Ok(Ok(Some(current))) if current == expected => Ok(()),
            Ok(Ok(Some(_))) => Err(SessionAdmissionError::Changed),
            _ => Err(SessionAdmissionError::Unavailable),
        }
    }

    fn installed<R>(
        &self,
        connection: Uuid,
        provider: &str,
        artifact: Uuid,
        borrow: impl FnOnce(&S) -> R,
    ) -> Result<(R, CancellationToken), SessionAdmissionError> {
        let state = self.state();
        if self.shutdown.is_cancelled() {
            return Err(SessionAdmissionError::Unavailable);
        }
        let session = state
            .ready
            .get(&connection)
            .ok_or(SessionAdmissionError::Unavailable)?;
        if session.provider != provider || session.artifact != artifact {
            return Err(SessionAdmissionError::Changed);
        }
        Ok((borrow(&session.session), session.retirement.token().clone()))
    }

    pub(crate) fn matching_sessions(
        &self,
        test: impl Fn(&mut S) -> bool,
    ) -> Vec<(Uuid, CancellationToken)> {
        self.state()
            .ready
            .iter_mut()
            .filter_map(|(&id, ready)| {
                test(&mut ready.session).then(|| (id, ready.retirement.token().clone()))
            })
            .collect()
    }

    pub fn stop_dispatch(&self) {
        let _state = self.state();
        self.shutdown.cancel();
    }

    pub fn len(&self) -> usize {
        let state = self.state();
        state.ready.len() + state.authentication.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<S> ConnectionRead<'_, S> {
    pub(crate) async fn ready_library<R>(
        &self,
        target: &LibraryTarget,
        borrow: impl FnOnce(&S) -> R,
    ) -> Result<(R, CancellationToken), SessionAdmissionError> {
        let pool = self
            .registry
            .pool
            .as_ref()
            .ok_or(SessionAdmissionError::Unavailable)?;
        let admitted = sqlx::query_scalar::<_, bool>(
            r#"
SELECT EXISTS(
    SELECT 1
    FROM libraries s
    JOIN connections c ON c.id = s.connection_id
    JOIN providers p ON p.provider_id = c.provider_id
    JOIN provider_sources origin ON origin.id = p.source_id
    WHERE
        s.id = $1 AND s.connection_id = $2
        AND s.provider_key_namespace = $3 AND s.provider_key_value = $4
        AND s.included AND s.removed_at IS NULL AND s.availability = 'available'
        AND c.status = 'ready'
        AND c.provider_id = $5 AND c.execution_revision = $6
        AND p.artifact_id = $7
        AND origin.revoked_at IS NULL AND NOT origin.restore_quarantined
)
"#,
        )
        .bind(target.id)
        .bind(self.connection)
        .bind(&target.namespace)
        .bind(&target.key)
        .bind(&target.provider)
        .bind(target.revision)
        .bind(target.artifact)
        .fetch_one(pool);
        match tokio::time::timeout(ADMISSION_TIMEOUT, admitted).await {
            Ok(Ok(true)) if target.connection == self.connection => {
                self.registry
                    .installed(self.connection, &target.provider, target.artifact, borrow)
            }
            Ok(Ok(_)) => Err(SessionAdmissionError::Changed),
            _ => Err(SessionAdmissionError::Unavailable),
        }
    }

    pub(crate) async fn ready<R>(
        &self,
        provider: &str,
        artifact: Uuid,
        borrow: impl FnOnce(&S) -> R,
    ) -> Result<(R, CancellationToken), SessionAdmissionError> {
        self.registry.require_artifact(provider, artifact).await?;
        self.registry
            .installed(self.connection, provider, artifact, borrow)
    }
}

impl<S> ConnectionTransition<'_, S> {
    pub(crate) fn install_ready(
        &self,
        provider: String,
        artifact: Uuid,
        session: S,
    ) -> Result<(), S> {
        let mut state = self.registry.state();
        if self.registry.shutdown.is_cancelled() {
            return Err(session);
        }
        let Entry::Vacant(slot) = state.ready.entry(self.connection) else {
            return Err(session);
        };
        slot.insert(ReadySession {
            provider,
            artifact,
            retirement: self.registry.shutdown.child_token().drop_guard(),
            session,
        });
        Ok(())
    }

    pub(crate) fn install_authentication(
        &self,
        session: AuthenticationSession<S>,
    ) -> Result<(), S> {
        let mut state = self.registry.state();
        if self.registry.shutdown.is_cancelled() {
            return Err(session.session);
        }
        let Entry::Vacant(slot) = state.authentication.entry(self.connection) else {
            return Err(session.session);
        };
        slot.insert(session);
        Ok(())
    }

    pub(crate) fn take_authentication(&self, id: Uuid) -> Option<AuthenticationSession<S>> {
        let mut state = self.registry.state();
        if self.registry.shutdown.is_cancelled() {
            return None;
        }
        match state.authentication.entry(self.connection) {
            Entry::Occupied(slot) if slot.get().id == id => Some(slot.remove()),
            _ => None,
        }
    }

    pub(crate) fn require_dispatch(&self) -> Result<(), SessionAdmissionError> {
        if self.registry.shutdown.is_cancelled() {
            return Err(SessionAdmissionError::Unavailable);
        }
        Ok(())
    }

    pub(crate) fn take_ready(&self) -> Option<S> {
        self.registry
            .state()
            .ready
            .remove(&self.connection)
            .map(|ready| ready.session)
    }
}

impl ConnectionTransition<'_, ProviderProcess> {
    pub(crate) fn authentication(&self) -> Option<AuthenticationBinding> {
        self.registry
            .state()
            .authentication
            .get(&self.connection)
            .map(|auth| AuthenticationBinding {
                id: auth.id,
                provider_id: auth.session.identity().provider_id.clone(),
                artifact: auth.artifact,
                expires_at: auth.expires_at,
            })
    }

    pub(crate) async fn retire_ready(&self) -> Result<Option<Retirement>, ProviderProcessError> {
        match self.take_ready() {
            Some(session) => session.retire().await.map(Some),
            None => Ok(None),
        }
    }

    pub(crate) async fn retire_authentication(&self) -> Result<(), ProviderProcessError> {
        let auth = self
            .registry
            .state()
            .authentication
            .remove(&self.connection);
        if let Some(auth) = auth {
            auth.session.retire().await?;
        }
        Ok(())
    }

    pub(crate) async fn retire_all(&self) -> Result<(), RetirementError> {
        let ready = self.retire_ready().await;
        let auth = self.retire_authentication().await;
        ready.and(auth).map_err(|_| RetirementError)
    }
}

impl ProcessSessionRegistry {
    pub(crate) async fn retire_expired_authentications(&self, now: OffsetDateTime) {
        let expired = self
            .state()
            .authentication
            .iter()
            .filter_map(|(connection, auth)| {
                (auth.expires_at <= now).then_some((*connection, auth.id))
            })
            .collect::<Vec<_>>();
        stream::iter(expired)
            .for_each_concurrent(MAX_CONCURRENT_RETIREMENTS, |(connection, id)| {
                self.retire_expired_authentication(connection, id, now)
            })
            .await;
    }

    async fn retire_expired_authentication(&self, connection: Uuid, id: Uuid, now: OffsetDateTime) {
        let access = self.access(connection);
        let Ok(_lifecycle) = access.lifecycle.clone().try_write_owned() else {
            return;
        };
        let expired = match self.state().authentication.entry(connection) {
            Entry::Occupied(slot) if slot.get().id == id && slot.get().expires_at <= now => {
                Some(slot.remove())
            }
            _ => None,
        };
        if let Some(authentication) = expired
            && let Err(error) = authentication.session.retire().await
        {
            tracing::warn!(
                connection.id = %connection,
                authentication.id = %id,
                %error,
                "provider retirement failed after a sign-in expired"
            );
        }
    }

    pub async fn retire_all(&self) -> Result<(), RetirementError> {
        self.stop_dispatch();
        let mut sessions = {
            let mut state = self.state();
            std::mem::take(&mut state.ready)
                .into_values()
                .map(|ready| ready.session)
                .chain(
                    std::mem::take(&mut state.authentication)
                        .into_values()
                        .map(|auth| auth.session),
                )
                .collect::<Vec<_>>()
                .into_iter()
        };
        let retirement = stream::iter(&mut sessions)
            .map(ProviderProcess::retire)
            .buffer_unordered(MAX_CONCURRENT_RETIREMENTS)
            .fold(
                false,
                |failed, result| async move { failed || result.is_err() },
            );
        match tokio::time::timeout(RETIREMENT_TIMEOUT, retirement).await {
            Ok(false) => Ok(()),
            _ => Err(RetirementError),
        }
    }
}

impl From<SessionAdmissionError> for ApplicationError {
    fn from(error: SessionAdmissionError) -> Self {
        match error {
            SessionAdmissionError::Unavailable => Self::new(
                ApplicationErrorCode::ConnectionUnavailable,
                "This connection is unavailable. Check it in Connections, then try again.",
            ),
            SessionAdmissionError::Changed => Self::new(
                ApplicationErrorCode::ProviderConflict,
                "The provider changed in the meantime. Try again.",
            ),
        }
    }
}

impl From<RetirementError> for ApplicationError {
    fn from(_: RetirementError) -> Self {
        Self::internal("Trakkin couldn't stop the provider of this connection. Try again.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn sync_capacity_does_not_block_other_reads_or_connections() {
        let sessions = ProcessSessionRegistry::<()>::default();
        let first = Uuid::from_u128(1);
        let second = Uuid::from_u128(2);
        let mut requests = Vec::new();
        for _ in 0..MAX_CONCURRENT_SYNC_CALLS {
            requests.push(sessions.read_sync(first).await.unwrap());
        }
        let waiting = sessions.read_sync(first);
        tokio::pin!(waiting);
        assert!(futures_util::poll!(&mut waiting).is_pending());
        let artwork = sessions.read(first).await.unwrap();
        let other_connection = sessions.transition(second).await.unwrap();
        let replacement = sessions.transition(first);
        tokio::pin!(replacement);
        assert!(futures_util::poll!(&mut replacement).is_pending());
        drop(artwork);
        drop(requests);
        let transition = replacement.await.unwrap();
        assert!(futures_util::poll!(&mut waiting).is_pending());
        sessions.stop_dispatch();
        assert!(matches!(
            waiting.await,
            Err(SessionAdmissionError::Unavailable)
        ));
        drop(transition);
        drop(other_connection);
    }

    #[tokio::test]
    async fn ready_session_is_fenced_by_installed_release_and_retirement() {
        let sessions = ProcessSessionRegistry::default();
        let id = Uuid::from_u128(1);
        let artifact = Uuid::from_u128(2);
        let transition = sessions.transition(id).await.unwrap();
        assert_eq!(
            transition.install_ready("fixture".into(), artifact, 1),
            Ok(())
        );
        assert_eq!(
            transition.install_ready("fixture".into(), artifact, 2),
            Err(2)
        );
        let (value, retired) = sessions
            .installed(id, "fixture", artifact, |ready| *ready)
            .unwrap();
        assert_eq!(value, 1);
        assert!(matches!(
            sessions.installed(id, "other", artifact, |_| ()),
            Err(SessionAdmissionError::Changed)
        ));
        let replacement = Uuid::from_u128(3);
        assert!(matches!(
            sessions.installed(id, "fixture", replacement, |_| ()),
            Err(SessionAdmissionError::Changed)
        ));
        assert!(!retired.is_cancelled());
        drop(sessions.state().ready.remove(&id));
        assert!(retired.is_cancelled());
        assert_eq!(
            transition.install_ready("fixture".into(), artifact, 2),
            Ok(())
        );
        let (value, reinstalled_retired) = sessions
            .installed(id, "fixture", artifact, |ready| *ready)
            .unwrap();
        assert_eq!(value, 2);
        assert!(retired.is_cancelled());
        assert!(!reinstalled_retired.is_cancelled());
        drop(sessions.state().ready.remove(&id));
        assert_eq!(
            transition.install_ready("fixture".into(), replacement, 3),
            Ok(())
        );
        let (_, retired) = sessions
            .installed(id, "fixture", replacement, |_| ())
            .unwrap();
        sessions.stop_dispatch();
        assert!(retired.is_cancelled());
        assert!(matches!(
            sessions.installed(id, "fixture", replacement, |_| ()),
            Err(SessionAdmissionError::Unavailable)
        ));
        assert_eq!(
            transition.install_ready("fixture".into(), replacement, 4),
            Err(4)
        );
    }

    #[tokio::test]
    async fn authentication_can_only_take_its_own_process() {
        let sessions = ProcessSessionRegistry::default();
        let connection = Uuid::from_u128(1);
        let active = Uuid::from_u128(2);
        let stale = Uuid::from_u128(3);
        let artifact = Uuid::from_u128(4);
        let transition = sessions.transition(connection).await.unwrap();
        transition
            .install_ready("fixture".into(), artifact, "ready")
            .unwrap();
        transition
            .install_authentication(AuthenticationSession {
                id: active,
                artifact,
                expires_at: OffsetDateTime::now_utc(),
                session: "auth",
            })
            .unwrap();
        assert!(transition.take_authentication(stale).is_none());
        let auth = transition.take_authentication(active).unwrap();
        assert_eq!(auth.session, "auth");
        transition.install_authentication(auth).unwrap();
        assert_eq!(
            sessions
                .installed(connection, "fixture", artifact, |session| *session)
                .unwrap()
                .0,
            "ready"
        );
        sessions.stop_dispatch();
        assert!(transition.take_authentication(active).is_none());
        assert_eq!(sessions.len(), 2);
    }
}
