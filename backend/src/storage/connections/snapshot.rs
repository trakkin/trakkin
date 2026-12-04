use std::collections::{HashMap, HashSet};

use sqlx::FromRow;
use trakkin_provider_sdk::control::model::{Key, SourceAvailability};
use uuid::Uuid;

use super::{
    ConnectionPersistenceError, PostgresConnectionRepository, codec::encode_source_capabilities,
    lock_active_connection,
};
use crate::services::connections::PublishConnectionSnapshot;

#[derive(FromRow)]
struct ExistingProviderRow {
    id: Uuid,
    provider_key_namespace: String,
    provider_key_value: String,
}

#[derive(sqlx::FromRow)]
struct ExistingSourceRow {
    id: Uuid,
    account_id: Uuid,
    provider_key_namespace: String,
    provider_key_value: String,
}

impl PostgresConnectionRepository {
    pub async fn publish_connection_snapshot(
        &self,
        command: PublishConnectionSnapshot,
    ) -> Result<(), ConnectionPersistenceError> {
        validate_snapshot(&command)?;
        let mut transaction = self.pool.begin().await?;
        super::require_deployment(
            &mut transaction,
            command.connection_id,
            command.expected_deployment,
        )
        .await?;
        lock_active_connection(&mut transaction, command.connection_id).await?;
        if let Some(discovery_id) = command.discovery_id {
            let discovery: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM connection_discoveries
WHERE
    connection_id = $1
    AND id = $2
    AND status = 'running'
    AND NOT cancel_requested
FOR SHARE
",
            )
            .bind(command.connection_id)
            .bind(discovery_id)
            .fetch_optional(&mut *transaction)
            .await?;
            if discovery.is_none() {
                return Err(ConnectionPersistenceError::DiscoveryOwnershipLost);
            }
        }
        sqlx::query(
            "UPDATE connections
SET
    status = 'ready',
    artwork = $3,
    execution_revision = execution_revision + 1,
    updated_at = $1
WHERE id = $2
",
        )
        .bind(command.published_at)
        .bind(command.connection_id)
        .bind(serde_json::to_value(&command.opened.artwork).expect("artwork serialization"))
        .execute(&mut *transaction)
        .await?;

        let existing_accounts = sqlx::query_as::<_, ExistingProviderRow>(
            "SELECT id, provider_key_namespace, provider_key_value
FROM accounts
WHERE connection_id = $1
",
        )
        .bind(command.connection_id)
        .fetch_all(&mut *transaction)
        .await?;
        let existing_account_ids = existing_provider_ids(existing_accounts);
        let mut account_ids = HashMap::new();
        for account in command.opened.accounts {
            let account_key = account.key;
            let provider_key = native_key(&account_key);
            let account_id = match existing_account_ids.get(&provider_key) {
                Some(id) => *id,
                None => crate::random_uuid()?,
            };
            sqlx::query(
                "INSERT INTO accounts (
    id, connection_id, provider_key_namespace, provider_key_value,
    display_name, first_seen_at, last_seen_at
) VALUES ($1, $2, $3, $4, $5, $6, $6)
ON CONFLICT (connection_id, provider_key_namespace, provider_key_value)
DO UPDATE SET
    display_name = excluded.display_name,
    last_seen_at = excluded.last_seen_at,
    removed_at = NULL
",
            )
            .bind(account_id)
            .bind(command.connection_id)
            .bind(&account_key.namespace)
            .bind(&account_key.value)
            .bind(account.display_name)
            .bind(command.published_at)
            .execute(&mut *transaction)
            .await
            .map_err(|error| {
                if let Some(database) = error.as_database_error()
                    && database.constraint() == Some("account_owner")
                {
                    return ConnectionPersistenceError::AccountOwnerConflict;
                }
                ConnectionPersistenceError::from(error)
            })?;
            account_ids.insert(provider_key, account_id);
        }
        for (provider_key, account_id) in &existing_account_ids {
            if !account_ids.contains_key(provider_key) {
                sqlx::query(
                    "UPDATE accounts
SET removed_at = $1, last_seen_at = $1
WHERE id = $2
",
                )
                .bind(command.published_at)
                .bind(account_id)
                .execute(&mut *transaction)
                .await?;
            }
        }

        let existing_sources = sqlx::query_as::<_, ExistingSourceRow>(
            "SELECT id, account_id, provider_key_namespace, provider_key_value
FROM sources
WHERE connection_id = $1
",
        )
        .bind(command.connection_id)
        .fetch_all(&mut *transaction)
        .await?;
        let existing_source_ids = existing_sources
            .into_iter()
            .map(|row| {
                (
                    (
                        row.account_id,
                        row.provider_key_namespace,
                        row.provider_key_value,
                    ),
                    row.id,
                )
            })
            .collect::<HashMap<_, _>>();
        let mut seen_source_keys = HashSet::new();
        for source in command.discovered.sources {
            let source_key = source.key;
            let source_kind = source.kind;
            let account_id = account_ids
                .get(&native_key(&source.account_key))
                .copied()
                .ok_or(ConnectionPersistenceError::UnknownSourceAccount)?;
            let source_provider_key = (
                account_id,
                source_key.namespace.clone(),
                source_key.value.clone(),
            );
            let source_id = match existing_source_ids.get(&source_provider_key) {
                Some(id) => *id,
                None => crate::random_uuid()?,
            };
            let (availability, removed_at) = match source.availability {
                SourceAvailability::Available => ("available", None),
                SourceAvailability::Unavailable => ("unavailable", None),
                SourceAvailability::Removed => ("removed", Some(command.published_at)),
            };
            sqlx::query(
                "INSERT INTO sources (
    id, connection_id, account_id, provider_key_namespace,
    provider_key_value, display_name, kind_namespace, kind_name,
    availability, capabilities, first_seen_at, last_seen_at, removed_at, artwork
) VALUES (
    $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $11, $12, $13
)
ON CONFLICT (
    connection_id, account_id, provider_key_namespace, provider_key_value
)
DO UPDATE SET
    display_name = excluded.display_name,
    kind_namespace = excluded.kind_namespace,
    kind_name = excluded.kind_name,
    availability = excluded.availability,
    capabilities = excluded.capabilities,
    artwork = excluded.artwork,
    capability_revision = sources.capability_revision + CASE
        WHEN
            sources.capabilities IS DISTINCT FROM excluded.capabilities
            OR sources.kind_namespace IS DISTINCT FROM excluded.kind_namespace
            OR sources.kind_name IS DISTINCT FROM excluded.kind_name
            THEN 1
        ELSE 0
    END,
    last_seen_at = excluded.last_seen_at,
    removed_at = excluded.removed_at
",
            )
            .bind(source_id)
            .bind(command.connection_id)
            .bind(account_id)
            .bind(&source_key.namespace)
            .bind(&source_key.value)
            .bind(source.display_name)
            .bind(source_kind.namespace)
            .bind(source_kind.name)
            .bind(availability)
            .bind(encode_source_capabilities(&source.capabilities))
            .bind(command.published_at)
            .bind(removed_at)
            .bind(serde_json::to_value(&source.artwork).expect("artwork serialization"))
            .execute(&mut *transaction)
            .await?;
            seen_source_keys.insert(source_provider_key);
        }
        for (provider_key, source_id) in existing_source_ids {
            if !seen_source_keys.contains(&provider_key) {
                sqlx::query(
                    "UPDATE sources
SET availability = 'removed', removed_at = $1, last_seen_at = $1
WHERE id = $2
",
                )
                .bind(command.published_at)
                .bind(source_id)
                .execute(&mut *transaction)
                .await?;
            }
        }

        transaction.commit().await?;
        Ok(())
    }
}

fn native_key(key: &Key) -> (String, String) {
    (key.namespace.clone(), key.value.clone())
}

fn validate_snapshot(
    command: &PublishConnectionSnapshot,
) -> Result<(), ConnectionPersistenceError> {
    let mut account_keys = HashSet::new();
    for account in &command.opened.accounts {
        if !account_keys.insert(&account.key) {
            return Err(ConnectionPersistenceError::DuplicateProviderKey("account"));
        }
    }
    let mut source_keys = HashSet::new();
    for source in &command.discovered.sources {
        if !source_keys.insert(&source.key) {
            return Err(ConnectionPersistenceError::DuplicateProviderKey("source"));
        }
        if !account_keys.contains(&source.account_key) {
            return Err(ConnectionPersistenceError::UnknownSourceAccount);
        }
    }
    Ok(())
}

fn existing_provider_ids(rows: Vec<ExistingProviderRow>) -> HashMap<(String, String), Uuid> {
    rows.into_iter()
        .map(|row| ((row.provider_key_namespace, row.provider_key_value), row.id))
        .collect()
}
