mod authentication;
mod credentials;
mod deletion;
mod error;
mod secrets;
mod snapshot;
mod sources;

pub use error::ConnectionPersistenceError;
pub(crate) use secrets::{
    clear_connection_secrets, decrypt_secret, encrypt_secret, remove_unreadable_secrets,
};

use sqlx::{FromRow, PgConnection, PgPool, Postgres, Transaction, types::Json};
use time::OffsetDateTime;
use trakkin_provider_sdk::common::ScalarValue;
use uuid::Uuid;

use crate::{
    adapters::contract::AdapterSetting,
    models::cron,
    services::connections::{
        ChangeConnectionChecks, ConnectionChecks, ConnectionStatus, ConnectionSummary,
        CreateConnection, MarkConnectionUnavailable, ReconfigureConnection, RenameConnection,
        StoredConnection, validate_named_values,
    },
};
use secrets::{apply_secret_patches, set_secret};

#[derive(Clone)]
pub struct ConnectionMasterKey([u8; 32]);

#[derive(Clone)]
pub struct PostgresConnectionRepository {
    pool: PgPool,
    master_key: ConnectionMasterKey,
    credential_changes: tokio::sync::broadcast::Sender<(Uuid, i64)>,
}

#[derive(FromRow)]
struct StoredConnectionRow {
    secret_revision: i64,
    provider_id: String,
    status: String,
}

#[derive(FromRow)]
struct ConnectionSummaryRow {
    user_id: Uuid,
    id: Uuid,
    provider_id: String,
    display_name: String,
    status: String,
    follow: bool,
    timer: Option<String>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

pub(crate) async fn owns_connection(
    pool: &PgPool,
    user_id: Uuid,
    connection: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS(
    SELECT 1 FROM connections
    WHERE user_id = $1 AND id = $2
)",
    )
    .bind(user_id)
    .bind(connection)
    .fetch_one(pool)
    .await
}

impl ConnectionMasterKey {
    pub fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl PostgresConnectionRepository {
    pub fn new(pool: PgPool, master_key: ConnectionMasterKey) -> Self {
        Self {
            pool,
            master_key,
            credential_changes: tokio::sync::broadcast::Sender::new(128),
        }
    }

    pub(crate) async fn require_ownership(
        &self,
        user_id: Uuid,
        connection: Uuid,
    ) -> Result<(), ConnectionPersistenceError> {
        if !owns_connection(&self.pool, user_id, connection).await? {
            return Err(ConnectionPersistenceError::ConnectionNotFound);
        }
        Ok(())
    }

    pub async fn store_connection(
        &self,
        command: CreateConnection,
    ) -> Result<(), ConnectionPersistenceError> {
        validate_connection_input(&command)?;
        let mut transaction = self.pool.begin().await?;
        let changed = sqlx::query(
            "INSERT INTO connections (
    id, provider_id, display_name, status, timer, next_scan_at, created_at,
    updated_at, user_id
) VALUES ($1, $2, $3, 'pending', $6, $7, $4, $4, $5)
ON CONFLICT (id) DO UPDATE SET
    provider_id = excluded.provider_id,
    secret_revision = connections.secret_revision + 1,
    display_name = excluded.display_name,
    status = 'pending',
    updated_at = excluded.updated_at
WHERE connections.user_id = excluded.user_id
",
        )
        .bind(command.connection_id)
        .bind(&command.provider_id)
        .bind(&command.display_name)
        .bind(command.created_at)
        .bind(command.user_id)
        .bind(cron::daily(command.created_at))
        .bind(command.created_at + time::Duration::DAY)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if changed == 0 {
            return Err(ConnectionPersistenceError::InvalidConnection);
        }
        replace_settings(
            &mut transaction,
            command.connection_id,
            command.settings,
            command.created_at,
        )
        .await?;
        clear_connection_secrets(&mut transaction, command.connection_id).await?;
        for secret in command.secrets {
            set_secret(
                &mut transaction,
                &self.master_key,
                command.connection_id,
                secret.key,
                secret.value,
                command.created_at,
            )
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    pub async fn load_connection(
        &self,
        connection_id: Uuid,
    ) -> Result<Option<StoredConnection>, ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        let Some(connection) = sqlx::query_as::<_, StoredConnectionRow>(
            "SELECT provider_id, status, secret_revision
FROM connections
WHERE id = $1 AND status <> 'disabled'
FOR SHARE
",
        )
        .bind(connection_id)
        .fetch_optional(&mut *transaction)
        .await?
        else {
            transaction.commit().await?;
            return Ok(None);
        };
        let settings = sqlx::query_as::<_, (String, Json<ScalarValue>)>(
            "SELECT setting_key, value
FROM connection_settings
WHERE connection_id = $1
ORDER BY setting_key
",
        )
        .bind(connection_id)
        .fetch_all(&mut *transaction)
        .await?
        .into_iter()
        .map(|(key, Json(value))| AdapterSetting { key, value })
        .collect();
        let secrets = self.read_secrets(&mut transaction, connection_id).await?;
        let stored = StoredConnection {
            connection_id,
            provider_id: connection.provider_id,
            status: parse_connection_status(&connection.status)?,
            secret_revision: connection.secret_revision,
            settings,
            secrets,
        };
        transaction.commit().await?;
        Ok(Some(stored))
    }

    pub async fn mark_connection_unavailable(
        &self,
        command: MarkConnectionUnavailable,
    ) -> Result<(), ConnectionPersistenceError> {
        let result = sqlx::query(
            "UPDATE connections
SET status = 'unavailable', updated_at = $1
WHERE id = $2 AND status <> 'disabled'
",
        )
        .bind(command.updated_at)
        .bind(command.connection_id)
        .execute(&self.pool)
        .await?;
        if result.rows_affected() != 1 {
            return Err(ConnectionPersistenceError::ConnectionNotFound);
        }
        Ok(())
    }

    pub async fn list_connections(
        &self,
    ) -> Result<Vec<ConnectionSummary>, ConnectionPersistenceError> {
        sqlx::query_as::<_, ConnectionSummaryRow>(
            "SELECT
    id, provider_id, display_name, status, follow, timer, created_at,
    updated_at, user_id
FROM connections
ORDER BY created_at, id
",
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(ConnectionSummaryRow::into_summary)
        .collect()
    }

    pub async fn get_connection_summary(
        &self,
        connection_id: Uuid,
    ) -> Result<Option<ConnectionSummary>, ConnectionPersistenceError> {
        sqlx::query_as::<_, ConnectionSummaryRow>(
            "SELECT
    id, provider_id, display_name, status, follow, timer, created_at,
    updated_at, user_id
FROM connections
WHERE id = $1
",
        )
        .bind(connection_id)
        .fetch_optional(&self.pool)
        .await?
        .map(ConnectionSummaryRow::into_summary)
        .transpose()
    }

    pub async fn rename_connection(
        &self,
        command: RenameConnection,
    ) -> Result<ConnectionSummary, ConnectionPersistenceError> {
        let display_name = command.display_name.trim();
        if display_name.is_empty() {
            return Err(ConnectionPersistenceError::InvalidConnection);
        }
        sqlx::query_as::<_, ConnectionSummaryRow>(
            "UPDATE connections
SET display_name = $1, updated_at = $2
WHERE id = $3
RETURNING
    id, provider_id, display_name, status, follow, timer, created_at,
    updated_at, user_id
",
        )
        .bind(display_name)
        .bind(command.renamed_at)
        .bind(command.connection_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ConnectionPersistenceError::ConnectionNotFound)?
        .into_summary()
    }

    pub async fn change_checks(
        &self,
        command: ChangeConnectionChecks,
        next: Option<OffsetDateTime>,
    ) -> Result<ConnectionSummary, ConnectionPersistenceError> {
        sqlx::query_as::<_, ConnectionSummaryRow>(
            "UPDATE connections
SET follow = $2, timer = $3, next_scan_at = $4, updated_at = $5
WHERE id = $1
RETURNING
    id, provider_id, display_name, status, follow, timer, created_at,
    updated_at, user_id
",
        )
        .bind(command.connection_id)
        .bind(command.checks.follow)
        .bind(command.checks.timer)
        .bind(next)
        .bind(command.changed_at)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ConnectionPersistenceError::ConnectionNotFound)?
        .into_summary()
    }

    pub async fn reconfigure_connection(
        &self,
        command: ReconfigureConnection,
    ) -> Result<ConnectionSummary, ConnectionPersistenceError> {
        command.validate()?;
        let mut transaction = self.pool.begin().await?;
        lock_active_connection(&mut transaction, command.connection_id).await?;
        replace_settings(
            &mut transaction,
            command.connection_id,
            command.settings,
            command.reconfigured_at,
        )
        .await?;
        if !command.secret_patches.is_empty() {
            apply_secret_patches(
                &mut transaction,
                &self.master_key,
                command.connection_id,
                command.secret_patches,
                command.reconfigured_at,
            )
            .await?;
        }
        cancel_reconnect(&mut transaction, command.connection_id).await?;
        let summary = sqlx::query_as::<_, ConnectionSummaryRow>(
            "UPDATE connections
SET
    status = 'pending',
    execution_revision = execution_revision + 1,
    updated_at = $1
WHERE id = $2
RETURNING
    id, provider_id, display_name, status, follow, timer, created_at,
    updated_at, user_id
",
        )
        .bind(command.reconfigured_at)
        .bind(command.connection_id)
        .fetch_one(&mut *transaction)
        .await?
        .into_summary()?;
        transaction.commit().await?;
        Ok(summary)
    }
}

async fn replace_settings(
    tx: &mut PgConnection,
    connection: Uuid,
    settings: Vec<AdapterSetting>,
    updated_at: OffsetDateTime,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM connection_settings WHERE connection_id = $1")
        .bind(connection)
        .execute(&mut *tx)
        .await?;
    for setting in settings {
        sqlx::query(
            "INSERT INTO connection_settings (connection_id, setting_key, value, updated_at)
VALUES ($1, $2, $3, $4)",
        )
        .bind(connection)
        .bind(setting.key)
        .bind(Json(setting.value))
        .bind(updated_at)
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

async fn cancel_reconnect(tx: &mut PgConnection, connection: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
DELETE FROM connection_discoveries
WHERE
    connection_id = $1
    AND (retry_at IS NOT NULL OR (retries > 0 AND NOT terminal))
"#,
    )
    .bind(connection)
    .execute(tx)
    .await?;
    Ok(())
}

fn validate_connection_input(command: &CreateConnection) -> Result<(), ConnectionPersistenceError> {
    if command.provider_id.is_empty() || command.display_name.is_empty() {
        return Err(ConnectionPersistenceError::InvalidConnection);
    }
    validate_named_values(
        command.settings.iter().map(|setting| setting.key.as_str()),
        "setting",
    )?;
    validate_named_values(
        command.secrets.iter().map(|secret| secret.key.as_str()),
        "secret",
    )?;
    Ok(())
}

impl ConnectionSummaryRow {
    fn into_summary(self) -> Result<ConnectionSummary, ConnectionPersistenceError> {
        Ok(ConnectionSummary {
            user_id: self.user_id,
            connection_id: self.id,
            provider_id: self.provider_id,
            display_name: self.display_name,
            status: parse_connection_status(&self.status)?,
            checks: ConnectionChecks {
                follow: self.follow,
                timer: self.timer,
            },
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

fn parse_connection_status(status: &str) -> Result<ConnectionStatus, ConnectionPersistenceError> {
    match status {
        "pending" => Ok(ConnectionStatus::Pending),
        "ready" => Ok(ConnectionStatus::Ready),
        "unavailable" => Ok(ConnectionStatus::Unavailable),
        "disabled" => Ok(ConnectionStatus::Disabled),
        _ => Err(ConnectionPersistenceError::InvalidConnection),
    }
}

pub(crate) async fn require_artifact(
    transaction: &mut Transaction<'_, Postgres>,
    connection: Uuid,
    expected: Option<Uuid>,
) -> Result<(), ConnectionPersistenceError> {
    let artifact = sqlx::query_scalar(
        "SELECT provider.artifact_id
FROM connections connection
JOIN providers provider ON provider.provider_id = connection.provider_id
JOIN provider_sources source ON source.id = provider.source_id
WHERE
    connection.id = $1
    AND source.revoked_at IS NULL
    AND NOT source.restore_quarantined
FOR KEY SHARE OF provider
FOR SHARE OF source
",
    )
    .bind(connection)
    .fetch_optional(&mut **transaction)
    .await?;
    if artifact != expected {
        return Err(ConnectionPersistenceError::ProviderReleaseChanged);
    }
    Ok(())
}

async fn lock_active_connection(
    transaction: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> Result<(), ConnectionPersistenceError> {
    sqlx::query_scalar::<_, Uuid>(
        r#"
SELECT id
FROM connections
WHERE id = $1 AND status <> 'disabled'
FOR UPDATE
"#,
    )
    .bind(id)
    .fetch_optional(&mut **transaction)
    .await?
    .ok_or(ConnectionPersistenceError::ConnectionNotFound)?;
    Ok(())
}
