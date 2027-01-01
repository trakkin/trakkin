use std::collections::{HashMap, HashSet};

use sqlx::{FromRow, PgConnection};
use trakkin_provider_sdk::control::{Account, Key, Library, Term};
use uuid::Uuid;

use super::{ConnectionError, ConnectionStore, lock_active, require_artifact};
use crate::models::connections::{LibraryAvailability, PublishConnection};

#[derive(FromRow)]
struct KnownAccount {
    id: Uuid,
    provider_key_namespace: String,
    provider_key_value: String,
    active: bool,
}

#[derive(FromRow)]
struct KnownLibrary {
    id: Uuid,
    account_id: Uuid,
    provider_key_namespace: String,
    provider_key_value: String,
    availability: LibraryAvailability,
    kind_namespace: String,
    kind_name: String,
}

impl ConnectionStore {
    /// Saves what the provider reported and makes the connection ready.
    pub async fn publish(&self, command: PublishConnection) -> Result<(), ConnectionError> {
        validate(&command)?;
        let connection_id = command.connection_id;
        let mut tx = self.pool.begin().await?;
        require_artifact(&mut tx, connection_id, command.expected_artifact).await?;
        lock_active(&mut tx, connection_id).await?;
        if let Some(discovery_id) = command.discovery_id {
            require_discovery(&mut tx, connection_id, discovery_id).await?;
        }
        let (account_ids, accounts_changed) =
            publish_accounts(&mut tx, connection_id, command.opened.accounts).await?;
        let libraries_changed = publish_libraries(
            &mut tx,
            connection_id,
            &account_ids,
            command.discovered.libraries,
        )
        .await?;
        // A session restart with the same scope must preserve callback URLs and history cursors.
        let revisions = i64::from(accounts_changed || libraries_changed);
        sqlx::query(
            r#"
UPDATE connections
SET
    status = 'ready',
    icon = $2,
    execution_revision = execution_revision + $3,
    updated_at = current_timestamp
WHERE id = $1
"#,
        )
        .bind(connection_id)
        .bind(&command.opened.icon)
        .bind(revisions)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

fn validate(command: &PublishConnection) -> Result<(), ConnectionError> {
    let mut accounts = HashSet::new();
    for account in &command.opened.accounts {
        if !accounts.insert(&account.key) {
            return Err(ConnectionError::DuplicateProviderKey("account"));
        }
    }
    let mut libraries = HashSet::new();
    for library in &command.discovered.libraries {
        if !libraries.insert(&library.key) {
            return Err(ConnectionError::DuplicateProviderKey("library"));
        }
        if !accounts.contains(&library.account_key) {
            return Err(ConnectionError::UnknownLibraryAccount);
        }
    }
    Ok(())
}

async fn require_discovery(
    tx: &mut PgConnection,
    connection_id: Uuid,
    discovery_id: Uuid,
) -> Result<(), ConnectionError> {
    sqlx::query(
        r#"
SELECT id FROM connection_discoveries
WHERE
    connection_id = $1 AND id = $2
    AND status = 'running' AND NOT cancel_requested
FOR SHARE
"#,
    )
    .bind(connection_id)
    .bind(discovery_id)
    .fetch_optional(tx)
    .await?
    .ok_or(ConnectionError::DiscoveryReplaced)?;
    Ok(())
}

/// Saves the accounts and returns their IDs, and whether one appeared or disappeared.
async fn publish_accounts(
    tx: &mut PgConnection,
    connection_id: Uuid,
    accounts: Vec<Account>,
) -> Result<(HashMap<Key, Uuid>, bool), ConnectionError> {
    let known: Vec<KnownAccount> = sqlx::query_as(
        r#"
SELECT
    id, provider_key_namespace, provider_key_value, removed_at IS NULL AS active
FROM accounts
WHERE connection_id = $1
"#,
    )
    .bind(connection_id)
    .fetch_all(&mut *tx)
    .await?;
    let mut known = known
        .into_iter()
        .map(|account| {
            let key = Key {
                namespace: account.provider_key_namespace,
                value: account.provider_key_value,
            };
            (key, (account.id, account.active))
        })
        .collect::<HashMap<_, _>>();
    let mut changed = false;
    let mut account_ids = HashMap::new();
    for account in accounts {
        let (account_id, active) = match known.remove(&account.key) {
            Some(known) => known,
            None => (crate::random_uuid()?, false),
        };
        changed |= !active;
        sqlx::query(
            r#"
INSERT INTO accounts (
    id, connection_id, provider_key_namespace, provider_key_value,
    display_name, first_seen_at, last_seen_at
) VALUES ($1, $2, $3, $4, $5, current_timestamp, current_timestamp)
ON CONFLICT (connection_id, provider_key_namespace, provider_key_value)
DO UPDATE SET
    display_name = excluded.display_name,
    last_seen_at = excluded.last_seen_at,
    removed_at = NULL
"#,
        )
        .bind(account_id)
        .bind(connection_id)
        .bind(&account.key.namespace)
        .bind(&account.key.value)
        .bind(account.display_name)
        .execute(&mut *tx)
        .await
        .map_err(|error| match error.as_database_error() {
            Some(database) if database.constraint() == Some("account_owner") => {
                ConnectionError::AccountTaken
            }
            _ => error.into(),
        })?;
        account_ids.insert(account.key, account_id);
    }
    let removed = known
        .into_values()
        .filter_map(|(id, active)| active.then_some(id))
        .collect::<Vec<_>>();
    if !removed.is_empty() {
        changed = true;
        sqlx::query(
            r#"
UPDATE accounts
SET removed_at = current_timestamp, last_seen_at = current_timestamp
WHERE id = any($1)
"#,
        )
        .bind(removed)
        .execute(tx)
        .await?;
    }
    Ok((account_ids, changed))
}

/// Saves the libraries and returns whether one appeared, disappeared or changed its kind.
async fn publish_libraries(
    tx: &mut PgConnection,
    connection_id: Uuid,
    account_ids: &HashMap<Key, Uuid>,
    libraries: Vec<Library>,
) -> Result<bool, ConnectionError> {
    let known: Vec<KnownLibrary> = sqlx::query_as(
        r#"
SELECT
    id, account_id, provider_key_namespace, provider_key_value,
    availability, kind_namespace, kind_name
FROM sources
WHERE connection_id = $1
"#,
    )
    .bind(connection_id)
    .fetch_all(&mut *tx)
    .await?;
    let mut known = known
        .into_iter()
        .map(|library| {
            let key = Key {
                namespace: library.provider_key_namespace,
                value: library.provider_key_value,
            };
            let kind = Term {
                namespace: library.kind_namespace,
                name: library.kind_name,
            };
            (
                (library.account_id, key),
                (library.id, library.availability, kind),
            )
        })
        .collect::<HashMap<_, _>>();
    let mut changed = false;
    for library in libraries {
        let account_id = *account_ids
            .get(&library.account_key)
            .ok_or(ConnectionError::UnknownLibraryAccount)?;
        let availability = LibraryAvailability::from(library.availability);
        let library_id = match known.remove(&(account_id, library.key.clone())) {
            Some((id, previous, kind)) => {
                changed |= previous != availability || kind != library.kind;
                id
            }
            None => {
                changed = true;
                crate::random_uuid()?
            }
        };
        sqlx::query(
            r#"
INSERT INTO sources (
    id, connection_id, account_id, provider_key_namespace,
    provider_key_value, display_name, icon, kind_namespace, kind_name,
    availability, first_seen_at, last_seen_at, removed_at
) VALUES (
    $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, current_timestamp,
    current_timestamp, CASE WHEN $10 = 'removed' THEN current_timestamp END
)
ON CONFLICT (
    connection_id, account_id, provider_key_namespace, provider_key_value
)
DO UPDATE SET
    display_name = excluded.display_name,
    icon = excluded.icon,
    kind_namespace = excluded.kind_namespace,
    kind_name = excluded.kind_name,
    availability = excluded.availability,
    last_seen_at = excluded.last_seen_at,
    removed_at = excluded.removed_at
"#,
        )
        .bind(library_id)
        .bind(connection_id)
        .bind(account_id)
        .bind(&library.key.namespace)
        .bind(&library.key.value)
        .bind(library.display_name)
        .bind(library.icon)
        .bind(library.kind.namespace)
        .bind(library.kind.name)
        .bind(availability)
        .execute(&mut *tx)
        .await?;
    }
    let removed = known
        .into_values()
        .filter(|(_, availability, _)| *availability != LibraryAvailability::Removed)
        .map(|(id, ..)| id)
        .collect::<Vec<_>>();
    if !removed.is_empty() {
        changed = true;
        sqlx::query(
            r#"
UPDATE sources
SET
    availability = 'removed', removed_at = current_timestamp,
    last_seen_at = current_timestamp
WHERE id = any($1)
"#,
        )
        .bind(removed)
        .execute(tx)
        .await?;
    }
    Ok(changed)
}
