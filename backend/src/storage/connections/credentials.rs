use time::OffsetDateTime;
use tokio::sync::broadcast;
use trakkin_provider_sdk::control::{CredentialsUpdate, Session, model::Secrets};
use uuid::Uuid;

use super::{
    ConnectionPersistenceError, PostgresConnectionRepository, StoredConnection,
    apply_secret_patches, require_deployment,
};
use crate::models::providers::ProviderDeployment;

enum CredentialReply {
    Unchanged,
    Saved { request: u64, revision: i64 },
    Stale { request: u64, current: Secrets },
    Changed(Secrets),
}

struct Binding {
    connection: Uuid,
    deployment: ProviderDeployment,
    candidate_revision: Option<i64>,
}

impl PostgresConnectionRepository {
    pub(crate) fn bind_credentials(
        &self,
        mut session: Session,
        stored: &StoredConnection,
        deployment: ProviderDeployment,
        candidate_revision: Option<i64>,
    ) {
        let binding = Binding {
            connection: stored.connection_id,
            deployment,
            candidate_revision,
        };
        let mut revision = stored.secret_revision;
        let repository = self.clone();
        let mut changes = self.credential_changes.subscribe();
        tokio::spawn(async move {
            // Subscribe before catching up: a refresh may have committed during process launch.
            let mut catch_up = true;
            loop {
                let update = if catch_up {
                    catch_up = false;
                    None
                } else {
                    tokio::select! {
                        update = session.next_update() => match update {
                            Ok(Some(update)) => Some(update),
                            _ => break,
                        },
                        change = changes.recv() => match change {
                            Ok((id, next)) if id != binding.connection || next <= revision => continue,
                            Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => None,
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                };
                let Ok(reply) = repository
                    .sync_credentials(&binding, revision, update)
                    .await
                else {
                    tracing::warn!(connection.id = %binding.connection, "Credential session could not synchronize with storage");
                    break;
                };
                let result = match reply {
                    CredentialReply::Unchanged => continue,
                    CredentialReply::Saved {
                        request,
                        revision: next,
                    } => {
                        revision = next;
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
                if result.is_err() {
                    break;
                }
            }
        });
    }

    async fn sync_credentials(
        &self,
        binding: &Binding,
        known_revision: i64,
        update: Option<CredentialsUpdate>,
    ) -> Result<CredentialReply, ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        require_deployment(
            &mut transaction,
            binding.connection,
            Some(binding.deployment),
        )
        .await?;
        let revision: i64 = sqlx::query_scalar(
            "SELECT secret_revision FROM connections
WHERE
    id = $1 AND status <> 'disabled'
    AND ($2::BIGINT IS NULL OR (status = 'ready' AND execution_revision = $2))
FOR UPDATE",
        )
        .bind(binding.connection)
        .bind(binding.candidate_revision)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(ConnectionPersistenceError::ConnectionNotFound)?;
        if let Some(update) = &update
            && update.base_revision > revision
        {
            return Err(ConnectionPersistenceError::InvalidConnection);
        }
        match update {
            Some(update) if update.base_revision == revision => {
                let revision = apply_secret_patches(
                    &mut transaction,
                    &self.master_key,
                    binding.connection,
                    update.patches,
                    OffsetDateTime::now_utc(),
                )
                .await?;
                transaction.commit().await?;
                let _ = self.credential_changes.send((binding.connection, revision));
                Ok(CredentialReply::Saved {
                    request: update.request_id,
                    revision,
                })
            }
            None if revision == known_revision => {
                transaction.commit().await?;
                Ok(CredentialReply::Unchanged)
            }
            update => {
                let values = self
                    .read_secrets(&mut transaction, binding.connection)
                    .await?;
                transaction.commit().await?;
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
