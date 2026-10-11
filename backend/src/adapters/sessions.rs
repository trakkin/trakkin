use std::{
    collections::{HashMap, hash_map::Entry},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use futures_util::{StreamExt, stream};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::{OwnedRwLockReadGuard, OwnedRwLockWriteGuard, RwLock};
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use crate::{
    adapters::contract::{AdapterRetirement, AdapterSession},
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
};

const MAXIMUM_CONCURRENT_RETIREMENTS: usize = 4;
const RETIREMENT_TIMEOUT: Duration = Duration::from_secs(20);
const ADMISSION_TIMEOUT: Duration = Duration::from_secs(5);

pub struct ProcessSessionRegistry<S> {
    state: Arc<Mutex<SessionState<S>>>,
    shutdown: CancellationToken,
    pool: Option<PgPool>,
}

struct SessionState<S> {
    ready: HashMap<Uuid, ReadySession<S>>,
    authentication: HashMap<Uuid, AuthenticationSession<S>>,
    access: HashMap<Uuid, Weak<RwLock<()>>>,
}

pub(crate) struct ConnectionRead<'a, S> {
    registry: &'a ProcessSessionRegistry<S>,
    connection: Uuid,
    _lifecycle: OwnedRwLockReadGuard<()>,
}

struct ReadySession<S> {
    retirement: DropGuard,
    session: S,
}

pub(crate) struct AuthenticationSession<S> {
    pub id: Uuid,
    pub expires_at: OffsetDateTime,
    pub session: S,
}

pub(crate) struct AuthenticationBinding {
    pub id: Uuid,
    pub provider_id: String,
    pub expires_at: OffsetDateTime,
}

pub(crate) struct ConnectionTransition<'a, S> {
    registry: &'a ProcessSessionRegistry<S>,
    pub connection: Uuid,
    _lifecycle: OwnedRwLockWriteGuard<()>,
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
pub(crate) enum SessionAdmissionError {
    #[error("connection is unavailable")]
    Unavailable,
    #[error("connection changed")]
    Changed,
}

#[derive(Clone, Copy, Debug, thiserror::Error)]
#[error("connection process could not be retired")]
pub struct ConnectionSessionRetirementError;

impl IntoApplicationError for SessionAdmissionError {
    fn into_application_error(self) -> ApplicationError {
        ApplicationError::new(
            match self {
                Self::Unavailable => ApplicationErrorCode::ConnectionUnavailable,
                Self::Changed => ApplicationErrorCode::ProviderConflict,
            },
            self.to_string(),
        )
    }
}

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
            state: Arc::new(Mutex::new(SessionState {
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
    pub fn for_scope(pool: PgPool) -> Self {
        Self {
            pool: Some(pool),
            ..Self::default()
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, SessionState<S>> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn access(&self, connection: Uuid) -> Arc<RwLock<()>> {
        let mut state = self.state();
        state.access.retain(|_, access| access.strong_count() > 0);
        if let Some(access) = state.access.get(&connection).and_then(Weak::upgrade) {
            return access;
        }
        let access = Arc::new(RwLock::new(()));
        state.access.insert(connection, Arc::downgrade(&access));
        access
    }

    pub(crate) async fn read(
        &self,
        connection: Uuid,
    ) -> Result<ConnectionRead<'_, S>, SessionAdmissionError> {
        let admission = self.access(connection).read_owned();
        tokio::select! {
            biased;
            () = self.shutdown.cancelled() => Err(SessionAdmissionError::Unavailable),
            result = tokio::time::timeout(ADMISSION_TIMEOUT, admission) =>
                result
                    .map(|lifecycle| ConnectionRead {
                        registry: self,
                        connection,
                        _lifecycle: lifecycle,
                    })
                    .map_err(|_| SessionAdmissionError::Unavailable),
        }
    }

    pub(crate) async fn transition(
        &self,
        connection: Uuid,
    ) -> Result<ConnectionTransition<'_, S>, SessionAdmissionError> {
        let lifecycle = tokio::select! {
            biased;
            () = self.shutdown.cancelled() => return Err(SessionAdmissionError::Unavailable),
            lifecycle = self.access(connection).write_owned() => lifecycle,
        };
        Ok(ConnectionTransition {
            registry: self,
            connection,
            _lifecycle: lifecycle,
        })
    }

    pub async fn provider_active(&self, provider: &str) -> Result<bool, sqlx::Error> {
        if self.shutdown.is_cancelled() {
            return Ok(false);
        }
        let Some(pool) = &self.pool else {
            return Ok(false);
        };
        let active: bool = sqlx::query_scalar(
            "SELECT EXISTS(
    SELECT 1
    FROM providers provider
    JOIN provider_sources source ON source.id = provider.source_id
    WHERE
        provider.provider_id = $1
        AND source.revoked_at IS NULL
)
",
        )
        .bind(provider)
        .fetch_one(pool)
        .await?;
        Ok(active && !self.shutdown.is_cancelled())
    }

    pub(crate) async fn require_provider(
        &self,
        provider: &str,
    ) -> Result<(), SessionAdmissionError> {
        match tokio::time::timeout(ADMISSION_TIMEOUT, self.provider_active(provider)).await {
            Ok(Ok(true)) => Ok(()),
            _ => Err(SessionAdmissionError::Unavailable),
        }
    }

    fn installed<R>(
        &self,
        connection: Uuid,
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
        Ok((borrow(&session.session), session.retirement.token().clone()))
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
        target: &super::provider::library::SourceTarget,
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
    FROM sources s
    JOIN connections c ON c.id = s.connection_id
    JOIN providers p ON p.provider_id = c.provider_id
    JOIN provider_sources origin ON origin.id = p.source_id
    WHERE
        s.id = $1 AND s.connection_id = $2
        AND s.provider_key_namespace = $3 AND s.provider_key_value = $4
        AND s.included AND s.removed_at IS NULL AND s.availability = 'available'
        AND c.status = 'ready'
        AND c.provider_id = $5 AND c.execution_revision = $6
        AND origin.revoked_at IS NULL
)
"#,
        )
        .bind(target.id)
        .bind(self.connection)
        .bind(&target.namespace)
        .bind(&target.key)
        .bind(&target.provider)
        .bind(target.revision)
        .fetch_one(pool);
        match tokio::time::timeout(ADMISSION_TIMEOUT, admitted).await {
            Ok(Ok(true)) if target.connection == self.connection => {
                self.registry.installed(self.connection, borrow)
            }
            Ok(Ok(_)) => Err(SessionAdmissionError::Changed),
            _ => Err(SessionAdmissionError::Unavailable),
        }
    }

    pub(crate) async fn ready<R>(
        &self,
        provider: &str,
        borrow: impl FnOnce(&S) -> R,
    ) -> Result<(R, CancellationToken), SessionAdmissionError> {
        self.registry.require_provider(provider).await?;
        self.registry.installed(self.connection, borrow)
    }
}

impl<S> ConnectionTransition<'_, S> {
    pub(crate) fn install_ready(&self, session: S) -> Result<(), S> {
        let mut state = self.registry.state();
        if self.registry.shutdown.is_cancelled() {
            return Err(session);
        }
        let Entry::Vacant(slot) = state.ready.entry(self.connection) else {
            return Err(session);
        };
        slot.insert(ReadySession {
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

impl<S: AdapterSession> ConnectionTransition<'_, S> {
    pub(crate) fn authentication(&self) -> Option<AuthenticationBinding> {
        self.registry
            .state()
            .authentication
            .get(&self.connection)
            .map(|auth| AuthenticationBinding {
                id: auth.id,
                provider_id: auth.session.identity().provider_id.clone(),
                expires_at: auth.expires_at,
            })
    }

    pub(crate) async fn retire_ready(&self) -> Result<Option<AdapterRetirement>, S::Error> {
        match self.take_ready() {
            Some(session) => session.retire().await.map(Some),
            None => Ok(None),
        }
    }

    pub(crate) async fn retire_authentication(&self) -> Result<(), S::Error> {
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

    pub(crate) async fn retire_all(&self) -> Result<(), ConnectionSessionRetirementError> {
        let ready = self.retire_ready().await;
        let auth = self.retire_authentication().await;
        ready
            .and(auth)
            .map_err(|_| ConnectionSessionRetirementError)
    }
}

impl<S: AdapterSession> ProcessSessionRegistry<S> {
    pub(crate) async fn retire_expired_authentications(&self, now: OffsetDateTime) {
        let expired = self
            .state()
            .authentication
            .iter()
            .filter_map(|(connection, auth)| {
                (auth.expires_at <= now).then_some((*connection, auth.id))
            })
            .collect::<Vec<_>>();
        stream::iter(expired).for_each_concurrent(MAXIMUM_CONCURRENT_RETIREMENTS, |(connection, id)| async move {
            let access = self.access(connection);
            let Ok(_lifecycle) = access.try_write_owned() else { return; };
            let auth = {
                let mut state = self.state();
                match state.authentication.entry(connection) {
                    Entry::Occupied(slot) if slot.get().id == id && slot.get().expires_at <= now => Some(slot.remove()),
                    _ => None,
                }
            };
            if let Some(auth) = auth && auth.session.retire().await.is_err() {
                tracing::warn!(connection.id = %connection, authentication.id = %id, "expired provider authentication could not be retired");
            }
        }).await;
    }

    pub async fn retire_all(&self) -> Result<(), ConnectionSessionRetirementError> {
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
            .map(AdapterSession::retire)
            .buffer_unordered(MAXIMUM_CONCURRENT_RETIREMENTS)
            .fold(
                false,
                |failed, result| async move { failed || result.is_err() },
            );
        match tokio::time::timeout(RETIREMENT_TIMEOUT, retirement).await {
            Ok(false) => Ok(()),
            _ => Err(ConnectionSessionRetirementError),
        }
    }
}

impl IntoApplicationError for ConnectionSessionRetirementError {
    fn into_application_error(self) -> ApplicationError {
        ApplicationError::internal(self.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ready_session_is_fenced_by_retirement() {
        let sessions = ProcessSessionRegistry::default();
        let id = Uuid::from_u128(1);
        let transition = sessions.transition(id).await.unwrap();
        assert_eq!(transition.install_ready(1), Ok(()));
        assert_eq!(transition.install_ready(2), Err(2));
        let (value, retired) = sessions.installed(id, |ready| *ready).unwrap();
        assert_eq!(value, 1);
        assert!(!retired.is_cancelled());
        drop(sessions.state().ready.remove(&id));
        assert!(retired.is_cancelled());
        assert_eq!(transition.install_ready(2), Ok(()));
        let (replacement, replacement_retired) = sessions.installed(id, |ready| *ready).unwrap();
        assert_eq!(replacement, 2);
        assert!(retired.is_cancelled());
        assert!(!replacement_retired.is_cancelled());
        sessions.stop_dispatch();
        assert!(replacement_retired.is_cancelled());
        assert!(matches!(
            sessions.installed(id, |_| ()),
            Err(SessionAdmissionError::Unavailable)
        ));
        assert_eq!(transition.install_ready(4), Err(4));
    }

    #[tokio::test]
    async fn authentication_can_only_take_its_own_process() {
        let sessions = ProcessSessionRegistry::default();
        let connection = Uuid::from_u128(1);
        let active = Uuid::from_u128(2);
        let stale = Uuid::from_u128(3);
        let transition = sessions.transition(connection).await.unwrap();
        transition.install_ready("ready").unwrap();
        transition
            .install_authentication(AuthenticationSession {
                id: active,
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
                .installed(connection, |session| *session)
                .unwrap()
                .0,
            "ready"
        );
        sessions.stop_dispatch();
        assert!(transition.take_authentication(active).is_none());
        assert_eq!(sessions.len(), 2);
    }
}
