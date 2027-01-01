use std::sync::{Arc, RwLock};

use tokio::sync::{Mutex, mpsc, oneshot};
use tokio_stream::{Stream, StreamExt, wrappers::ReceiverStream};
use tokio_util::sync::CancellationToken;
use tonic::Status;

use super::{
    Failure, FailureKind, SecretPatch, SecretValue,
    codec::check_message_size,
    validation,
    wire::{self, host_message::Message as Host, provider_message::Message as Provider},
};
use crate::{
    codec::{decode_many, encode_many},
    common::ValidationError,
};

pub type Revision = i64;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Secrets {
    pub revision: Revision,
    pub values: Vec<SecretValue>,
}

#[derive(Debug, thiserror::Error)]
pub enum CredentialsError {
    #[error("credentials were changed by another process")]
    Stale { current: Secrets },
    #[error("invalid credential update")]
    Invalid,
    #[error("credential session disconnected")]
    Disconnected,
}

/// A process-wide view of a connection's host-owned credentials. Clone this
/// handle into clients rather than caching tokens in a provider session.
#[derive(Clone, Debug)]
pub struct Credentials {
    state: Arc<RwLock<Option<Secrets>>>,
    updates: mpsc::Sender<Update>,
    refresh: Arc<Mutex<()>>,
}

struct Update {
    base: Secrets,
    patches: Vec<SecretPatch>,
    reply: oneshot::Sender<Result<Revision, CredentialsError>>,
}

pub struct CredentialsUpdate {
    pub request_id: u64,
    pub base_revision: Revision,
    pub patches: Vec<SecretPatch>,
}

pub struct Session {
    pub(super) incoming: tonic::Streaming<wire::ProviderMessage>,
    pub(super) outgoing: mpsc::Sender<wire::HostMessage>,
}

impl Secrets {
    pub(super) fn decode(
        revision: Revision,
        values: Vec<wire::SecretValue>,
    ) -> Result<Self, ValidationError> {
        validation::secrets(revision, &values)?;
        Ok(Self {
            revision,
            values: decode_many(values)?,
        })
    }

    fn apply(&mut self, patches: Vec<SecretPatch>) {
        for patch in patches {
            self.values.retain(|value| value.key != patch.key());
            if let SecretPatch::Set { key, value } = patch {
                self.values.push(SecretValue { key, value });
            }
        }
        self.values.sort_by(|a, b| a.key.cmp(&b.key));
    }
}

impl From<CredentialsError> for Failure {
    fn from(_: CredentialsError) -> Self {
        Failure::new(
            FailureKind::Unavailable,
            "Trakkin couldn't save the credentials.",
        )
    }
}

impl Credentials {
    fn channel() -> (Self, mpsc::Receiver<Update>) {
        let (updates, requests) = mpsc::channel(1);
        (
            Self {
                state: Arc::default(),
                updates,
                refresh: Arc::default(),
            },
            requests,
        )
    }

    #[cfg(feature = "testing")]
    pub fn for_testing<'a>(secrets: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let (credentials, mut requests) = Self::channel();
        let values = secrets
            .into_iter()
            .map(|(key, text)| SecretValue {
                key: key.into(),
                value: text.into(),
            })
            .collect();
        credentials.install(Secrets {
            revision: 0,
            values,
        });
        let state = credentials.state.clone();
        tokio::spawn(async move {
            while let Some(update) = requests.recv().await {
                let revision = update.base.revision + 1;
                let mut guard = state.write().unwrap();
                let current = guard.as_mut().unwrap();
                let result = if current.revision != update.base.revision {
                    Err(CredentialsError::Stale {
                        current: current.clone(),
                    })
                } else {
                    current.apply(update.patches);
                    current.revision = revision;
                    Ok(revision)
                };
                let _ = update.reply.send(result);
            }
        });
        credentials
    }

    pub(super) fn install(&self, secrets: Secrets) {
        let mut state = self.state.write().unwrap();
        if state
            .as_ref()
            .is_none_or(|previous| previous.revision < secrets.revision)
        {
            *state = Some(secrets);
        }
    }

    pub fn current(&self) -> Secrets {
        self.state
            .read()
            .unwrap()
            .clone()
            .expect("initialized before provider dispatch")
    }

    /// Await host persistence before using a newly issued token or reporting
    /// authentication complete. On Stale, retry with the returned snapshot.
    pub async fn update(&self, patches: Vec<SecretPatch>) -> Result<Revision, CredentialsError> {
        self.save(self.current(), patches).await
    }

    pub async fn update_if_current(
        &self,
        revision: Revision,
        patches: Vec<SecretPatch>,
    ) -> Result<Revision, CredentialsError> {
        let current = self.current();
        if current.revision != revision {
            return Err(CredentialsError::Stale { current });
        }
        self.save(current, patches).await
    }

    async fn save(
        &self,
        base: Secrets,
        patches: Vec<SecretPatch>,
    ) -> Result<Revision, CredentialsError> {
        if base.revision == Revision::MAX
            || patches.is_empty()
            || validation::secret_patches(&encode_many(patches.clone())).is_err()
        {
            return Err(CredentialsError::Invalid);
        }
        let (reply, result) = oneshot::channel();
        self.updates
            .send(Update {
                base,
                patches,
                reply,
            })
            .await
            .map_err(|_| CredentialsError::Disconnected)?;
        result.await.map_err(|_| CredentialsError::Disconnected)?
    }

    /// Refresh only the revision rejected by the service. If another request
    /// or process won the race, return its credentials without refreshing again.
    pub async fn refresh_with<F, E>(
        &self,
        rejected: Revision,
        refresh: impl FnOnce(Secrets) -> F,
    ) -> Result<Secrets, E>
    where
        F: Future<Output = Result<Vec<SecretPatch>, E>>,
        E: From<CredentialsError>,
    {
        let _guard = self.refresh.lock().await;
        let current = self.current();
        if current.revision != rejected {
            return Ok(current);
        }
        let refreshed = refresh(current).await;
        let current = self.current();
        if current.revision != rejected {
            return Ok(current);
        }
        match self.save(current, refreshed?).await {
            Ok(_) | Err(CredentialsError::Stale { .. }) => Ok(self.current()),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn connect(
        incoming: tonic::Streaming<wire::HostMessage>,
        shutdown: CancellationToken,
    ) -> (Self, ReceiverStream<Result<wire::ProviderMessage, Status>>) {
        let (credentials, updates) = Self::channel();
        let (outgoing, messages) = mpsc::channel(1);
        let handle = credentials.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = shutdown.cancelled() => {}
                _ = outgoing.closed() => {}
                _ = handle.run(updates, incoming, &outgoing) => {}
            }
        });
        (credentials, ReceiverStream::new(messages))
    }

    async fn run(
        &self,
        mut updates: mpsc::Receiver<Update>,
        mut incoming: impl Stream<Item = Result<wire::HostMessage, Status>> + Unpin,
        outgoing: &mpsc::Sender<Result<wire::ProviderMessage, Status>>,
    ) -> Option<()> {
        let mut request_id = 0;
        let mut pending = None;
        loop {
            tokio::select! {
                update = updates.recv(), if pending.is_none() => {
                    let update = update?;
                    request_id += 1;
                    let message = update.message(request_id);
                    if check_message_size(&message).is_err() {
                        update.answer(Err(CredentialsError::Invalid));
                        continue;
                    }
                    outgoing.send(Ok(message)).await.ok()?;
                    pending = Some(update);
                }
                message = incoming.next() => {
                    if let Some(message) = message?.ok()?.message {
                        self.receive(message, request_id, &mut pending)?;
                    }
                }
            }
        }
    }

    /// Returns `None` if the host broke the protocol, which ends the session.
    fn receive(&self, message: Host, request_id: u64, pending: &mut Option<Update>) -> Option<()> {
        match message {
            Host::CredentialsChanged(changed) => {
                self.install(Secrets::decode(changed.revision, changed.secrets).ok()?);
            }
            Host::CredentialsAck(ack) if ack.request_id == request_id => {
                let mut update = pending.take()?;
                if update.base.revision.checked_add(1) != Some(ack.revision) {
                    return None;
                }
                update.base.apply(std::mem::take(&mut update.patches));
                update.base.revision = ack.revision;
                self.install(std::mem::take(&mut update.base));
                update.answer(Ok(ack.revision));
            }
            Host::CredentialsStale(stale) if stale.request_id == request_id => {
                let update = pending.take()?;
                if stale.revision <= update.base.revision {
                    return None;
                }
                self.install(Secrets::decode(stale.revision, stale.secrets).ok()?);
                update.answer(Err(CredentialsError::Stale {
                    current: self.current(),
                }));
            }
            _ => return None,
        }
        Some(())
    }
}

impl Update {
    fn message(&self, request_id: u64) -> wire::ProviderMessage {
        wire::ProviderMessage {
            message: Some(Provider::CredentialsUpdate(wire::CredentialsUpdate {
                request_id,
                base_revision: self.base.revision,
                patches: encode_many(self.patches.clone()),
            })),
        }
    }

    fn answer(self, result: Result<Revision, CredentialsError>) {
        let _ = self.reply.send(result);
    }
}

impl Session {
    #[cfg(feature = "testing")]
    pub async fn serve_in_memory(mut self, mut current: Secrets) -> Result<Secrets, Status> {
        while let Some(update) = self.next_update().await? {
            if current.revision == update.base_revision {
                current.apply(update.patches);
                current.revision = current
                    .revision
                    .checked_add(1)
                    .ok_or_else(|| Status::out_of_range("secret revision exhausted"))?;
                self.ack(update.request_id, current.revision).await?;
            } else {
                self.stale(update.request_id, current.clone()).await?;
            }
        }
        Ok(current)
    }

    pub async fn next_update(&mut self) -> Result<Option<CredentialsUpdate>, Status> {
        while let Some(message) = self.incoming.message().await? {
            check_message_size(&message).map_err(invalid)?;
            let update = match message.message {
                Some(Provider::CredentialsUpdate(update)) => update,
                Some(Provider::Handshake(_)) => {
                    return Err(Status::invalid_argument("duplicate session handshake"));
                }
                None => continue,
            };
            if update.patches.is_empty()
                || !(0..Revision::MAX).contains(&update.base_revision)
                || update.request_id == 0
            {
                return Err(Status::invalid_argument("invalid credentials update"));
            }
            validation::secret_patches(&update.patches).map_err(invalid)?;
            return Ok(Some(CredentialsUpdate {
                request_id: update.request_id,
                base_revision: update.base_revision,
                patches: decode_many(update.patches).map_err(invalid)?,
            }));
        }
        Ok(None)
    }

    pub async fn ack(&self, request_id: u64, revision: Revision) -> Result<(), Status> {
        self.send(Host::CredentialsAck(wire::CredentialsAck {
            request_id,
            revision,
        }))
        .await
    }

    pub async fn stale(&self, request_id: u64, current: Secrets) -> Result<(), Status> {
        self.send(Host::CredentialsStale(wire::CredentialsStale {
            request_id,
            revision: current.revision,
            secrets: encode_many(current.values),
        }))
        .await
    }

    pub async fn changed(&self, current: Secrets) -> Result<(), Status> {
        self.send(Host::CredentialsChanged(wire::CredentialsChanged {
            revision: current.revision,
            secrets: encode_many(current.values),
        }))
        .await
    }

    async fn send(&self, message: Host) -> Result<(), Status> {
        let message = wire::HostMessage {
            message: Some(message),
        };
        check_message_size(&message).map_err(invalid)?;
        self.outgoing
            .send(message)
            .await
            .map_err(|_| Status::unavailable("session closed"))
    }
}

fn invalid(error: ValidationError) -> Status {
    Status::invalid_argument(error.to_string())
}
