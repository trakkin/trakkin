use tokio::sync::broadcast::{self, error::RecvError};
use trakkin_provider_sdk::control::{CredentialsUpdate, Secrets, Session};
use uuid::Uuid;

use super::{ConnectionError, ConnectionStore, require_artifact, secrets::patch_secrets};
use crate::models::connections::StoredConnection;

enum CredentialReply {
    Unchanged,
    Saved { request: u64, revision: i64 },
    Stale { request: u64, current: Secrets },
    Changed(Secrets),
}

struct Binding {
    connection_id: Uuid,
    artifact_id: Uuid,
    candidate_revision: Option<i64>,
}

impl ConnectionStore {
    /// Keeps the secrets of a running provider and the stored ones the same.
    pub(crate) fn bind_credentials(
        &self,
        session: Session,
        stored: &StoredConnection,
        artifact_id: Uuid,
        candidate_revision: Option<i64>,
    ) {
        let binding = Binding {
            connection_id: stored.connection_id,
            artifact_id,
            candidate_revision,
        };
        let store = self.clone();
        // Subscribe before catching up: a refresh may have committed during process launch.
        let changes = self.credential_changes.subscribe();
        let revision = stored.secret_revision;
        tokio::spawn(async move {
            let connection_id = binding.connection_id;
            if let Err(error) = store.keep_bound(session, binding, revision, changes).await {
                tracing::warn!(
                    connection.id = %connection_id,
                    %error,
                    "credential synchronization failed"
                );
            }
        });
    }

    async fn keep_bound(
        &self,
        mut session: Session,
        binding: Binding,
        mut revision: i64,
        mut changes: broadcast::Receiver<(Uuid, i64)>,
    ) -> Result<(), ConnectionError> {
        let mut update = None;
        loop {
            let reply = self.sync_credentials(&binding, revision, update).await?;
            let sent = match reply {
                CredentialReply::Unchanged => Ok(()),
                CredentialReply::Saved {
                    request,
                    revision: saved,
                } => {
                    revision = saved;
                    session.ack(request, revision).await
                }
                CredentialReply::Stale { request, current } => {
                    revision = current.revision;
                    session.stale(request, current).await
                }
                CredentialReply::Changed(current) => {
                    revision = current.revision;
                    session.changed(current).await
                }
            };
            if sent.is_err() {
                return Ok(());
            }
            update = tokio::select! {
                update = session.next_update() => match update {
                    Ok(Some(update)) => Some(update),
                    _ => return Ok(()),
                },
                open = changed(&mut changes, binding.connection_id, revision) => {
                    if !open {
                        return Ok(());
                    }
                    None
                }
            };
        }
    }

    async fn sync_credentials(
        &self,
        binding: &Binding,
        known_revision: i64,
        update: Option<CredentialsUpdate>,
    ) -> Result<CredentialReply, ConnectionError> {
        let mut tx = self.pool.begin().await?;
        require_artifact(&mut tx, binding.connection_id, Some(binding.artifact_id)).await?;
        let revision: i64 = sqlx::query_scalar(
            r#"
SELECT secret_revision FROM connections
WHERE
    id = $1 AND status <> 'disabled'
    AND ($2::bigint IS NULL OR (status = 'ready' AND execution_revision = $2))
FOR UPDATE
"#,
        )
        .bind(binding.connection_id)
        .bind(binding.candidate_revision)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ConnectionError::NotFound)?;
        match update {
            Some(update) if update.base_revision > revision => {
                Err(ConnectionError::UnknownCredentials)
            }
            Some(update) if update.base_revision == revision => {
                let revision = patch_secrets(
                    &mut tx,
                    &self.master_key,
                    binding.connection_id,
                    update.patches,
                )
                .await?;
                tx.commit().await?;
                let _ = self
                    .credential_changes
                    .send((binding.connection_id, revision));
                Ok(CredentialReply::Saved {
                    request: update.request_id,
                    revision,
                })
            }
            None if revision == known_revision => Ok(CredentialReply::Unchanged),
            update => {
                let values = self.secrets(&mut tx, binding.connection_id).await?;
                tx.commit().await?;
                let current = Secrets { revision, values };
                Ok(match update {
                    Some(update) => CredentialReply::Stale {
                        request: update.request_id,
                        current,
                    },
                    None => CredentialReply::Changed(current),
                })
            }
        }
    }
}

/// Waits until the connection's secrets may have changed, and returns false once nothing can
/// change them any more.
async fn changed(
    changes: &mut broadcast::Receiver<(Uuid, i64)>,
    connection_id: Uuid,
    revision: i64,
) -> bool {
    loop {
        match changes.recv().await {
            Ok((id, next)) if id == connection_id && next > revision => return true,
            Ok(_) => {}
            Err(RecvError::Lagged(_)) => return true,
            Err(RecvError::Closed) => return false,
        }
    }
}
