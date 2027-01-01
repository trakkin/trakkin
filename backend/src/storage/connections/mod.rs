mod authentication;
mod credentials;
mod deletion;
mod error;
mod libraries;
mod publication;
mod secrets;

pub use error::ConnectionError;
pub(crate) use secrets::{
    clear_connection_secrets, decrypt_secret, encrypt_secret, remove_unreadable_secrets,
};

use sqlx::{FromRow, PgConnection, PgPool, types::Json};
use time::{Duration, OffsetDateTime};
use tokio::sync::broadcast;
use trakkin_provider_sdk::{common::ScalarValue, control::ConfigurationValue};
use uuid::Uuid;

use crate::models::{
    connections::{
        Connection, ConnectionChecks, ConnectionStatus, CreateConnection, ReconfigureConnection,
        StoredConnection,
    },
    cron,
};
use secrets::{patch_secrets, save_secret};

#[derive(Clone)]
pub struct ConnectionMasterKey([u8; 32]);

#[derive(Clone)]
pub struct ConnectionStore {
    pool: PgPool,
    master_key: ConnectionMasterKey,
    credential_changes: broadcast::Sender<(Uuid, i64)>,
}

#[derive(FromRow)]
struct StoredConnectionRow {
    provider_id: String,
    status: ConnectionStatus,
    secret_revision: i64,
}

impl ConnectionMasterKey {
    pub fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl ConnectionStore {
    pub fn new(pool: PgPool, master_key: ConnectionMasterKey) -> Self {
        Self {
            pool,
            master_key,
            credential_changes: broadcast::Sender::new(128),
        }
    }

    pub(crate) async fn require_ownership(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
    ) -> Result<(), ConnectionError> {
        let mut connection = self.pool.acquire().await?;
        require_ownership(&mut connection, user_id, connection_id).await
    }

    pub async fn connections(&self) -> Result<Vec<Connection>, ConnectionError> {
        Ok(
            sqlx::query_as("SELECT * FROM connections ORDER BY created_at, id")
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn connection(
        &self,
        connection_id: Uuid,
    ) -> Result<Option<Connection>, ConnectionError> {
        Ok(sqlx::query_as("SELECT * FROM connections WHERE id = $1")
            .bind(connection_id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// The connection with its secrets, unless it's being deleted.
    pub async fn stored(
        &self,
        connection_id: Uuid,
    ) -> Result<Option<StoredConnection>, ConnectionError> {
        let mut tx = self.pool.begin().await?;
        let connection: Option<StoredConnectionRow> = sqlx::query_as(
            r#"
SELECT provider_id, status, secret_revision
FROM connections
WHERE id = $1 AND status <> 'disabled'
FOR SHARE
"#,
        )
        .bind(connection_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(connection) = connection else {
            return Ok(None);
        };
        let settings: Vec<(String, Json<ScalarValue>)> = sqlx::query_as(
            r#"
SELECT setting_key, value
FROM connection_settings
WHERE connection_id = $1
ORDER BY setting_key
"#,
        )
        .bind(connection_id)
        .fetch_all(&mut *tx)
        .await?;
        let secrets = self.secrets(&mut tx, connection_id).await?;
        tx.commit().await?;
        Ok(Some(StoredConnection {
            connection_id,
            provider_id: connection.provider_id,
            status: connection.status,
            secret_revision: connection.secret_revision,
            settings: settings
                .into_iter()
                .map(|(key, Json(value))| ConfigurationValue { key, value })
                .collect(),
            secrets,
        }))
    }

    pub async fn create(&self, command: CreateConnection) -> Result<Connection, ConnectionError> {
        let now = OffsetDateTime::now_utc();
        let mut tx = self.pool.begin().await?;
        let connection = sqlx::query_as(
            r#"
INSERT INTO connections (
    id, user_id, provider_id, display_name, status, timer, next_scan_at,
    created_at, updated_at
) VALUES (
    $1, $2, $3, $4, 'pending', $5, $6, current_timestamp, current_timestamp
)
ON CONFLICT (id) DO UPDATE
    SET
        provider_id = excluded.provider_id,
        secret_revision = connections.secret_revision + 1,
        display_name = excluded.display_name,
        status = 'pending',
        updated_at = excluded.updated_at
    WHERE connections.user_id = excluded.user_id
RETURNING *
"#,
        )
        .bind(command.connection_id)
        .bind(command.user_id)
        .bind(&command.provider_id)
        .bind(&command.display_name)
        .bind(cron::daily(now))
        .bind(now + Duration::DAY)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ConnectionError::NotFound)?;
        replace_settings(&mut tx, command.connection_id, command.settings).await?;
        clear_connection_secrets(&mut tx, command.connection_id).await?;
        for secret in command.secrets {
            save_secret(&mut tx, &self.master_key, command.connection_id, secret).await?;
        }
        tx.commit().await?;
        Ok(connection)
    }

    pub async fn rename(
        &self,
        connection_id: Uuid,
        display_name: &str,
    ) -> Result<Connection, ConnectionError> {
        sqlx::query_as(
            r#"
UPDATE connections
SET display_name = $2, updated_at = current_timestamp
WHERE id = $1
RETURNING *
"#,
        )
        .bind(connection_id)
        .bind(display_name)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ConnectionError::NotFound)
    }

    pub async fn update_checks(
        &self,
        connection_id: Uuid,
        checks: ConnectionChecks,
        next_scan_at: Option<OffsetDateTime>,
    ) -> Result<Connection, ConnectionError> {
        sqlx::query_as(
            r#"
UPDATE connections
SET
    follow = $2, timer = $3, next_scan_at = $4, updated_at = current_timestamp
WHERE id = $1
RETURNING *
"#,
        )
        .bind(connection_id)
        .bind(checks.follow)
        .bind(checks.timer)
        .bind(next_scan_at)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ConnectionError::NotFound)
    }

    pub async fn reconfigure(
        &self,
        command: ReconfigureConnection,
    ) -> Result<Connection, ConnectionError> {
        let mut tx = self.pool.begin().await?;
        lock_active(&mut tx, command.connection_id).await?;
        replace_settings(&mut tx, command.connection_id, command.settings).await?;
        if !command.secret_patches.is_empty() {
            patch_secrets(
                &mut tx,
                &self.master_key,
                command.connection_id,
                command.secret_patches,
            )
            .await?;
        }
        cancel_reconnect(&mut tx, command.connection_id).await?;
        let connection = sqlx::query_as(
            r#"
UPDATE connections
SET
    status = 'pending',
    execution_revision = execution_revision + 1,
    updated_at = current_timestamp
WHERE id = $1
RETURNING *
"#,
        )
        .bind(command.connection_id)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(connection)
    }

    pub async fn mark_unavailable(&self, connection_id: Uuid) -> Result<(), ConnectionError> {
        let updated = sqlx::query(
            r#"
UPDATE connections
SET status = 'unavailable', updated_at = current_timestamp
WHERE id = $1 AND status <> 'disabled'
"#,
        )
        .bind(connection_id)
        .execute(&self.pool)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(ConnectionError::NotFound);
        }
        Ok(())
    }
}

pub(crate) async fn require_ownership(
    tx: &mut PgConnection,
    user_id: Uuid,
    connection_id: Uuid,
) -> Result<(), ConnectionError> {
    let owned: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM connections WHERE id = $1 AND user_id = $2)",
    )
    .bind(connection_id)
    .bind(user_id)
    .fetch_one(tx)
    .await?;
    owned.then_some(()).ok_or(ConnectionError::NotFound)
}

/// Refuses work that started with another release of the provider.
pub(crate) async fn require_artifact(
    tx: &mut PgConnection,
    connection_id: Uuid,
    expected: Option<Uuid>,
) -> Result<(), ConnectionError> {
    let artifact: Option<Uuid> = sqlx::query_scalar(
        r#"
SELECT p.artifact_id
FROM connections c
JOIN providers p ON p.provider_id = c.provider_id
JOIN provider_sources s ON s.id = p.source_id
WHERE c.id = $1 AND s.revoked_at IS NULL AND NOT s.restore_quarantined
FOR KEY SHARE OF p
FOR SHARE OF s
"#,
    )
    .bind(connection_id)
    .fetch_optional(tx)
    .await?;
    if artifact != expected {
        return Err(ConnectionError::ProviderChanged);
    }
    Ok(())
}

async fn lock_active(tx: &mut PgConnection, connection_id: Uuid) -> Result<(), ConnectionError> {
    sqlx::query(
        r#"
SELECT id FROM connections
WHERE id = $1 AND status <> 'disabled'
FOR UPDATE
"#,
    )
    .bind(connection_id)
    .fetch_optional(tx)
    .await?
    .ok_or(ConnectionError::NotFound)?;
    Ok(())
}

async fn replace_settings(
    tx: &mut PgConnection,
    connection_id: Uuid,
    settings: Vec<ConfigurationValue>,
) -> Result<(), ConnectionError> {
    sqlx::query("DELETE FROM connection_settings WHERE connection_id = $1")
        .bind(connection_id)
        .execute(&mut *tx)
        .await?;
    for setting in settings {
        sqlx::query(
            r#"
INSERT INTO connection_settings (connection_id, setting_key, value, updated_at)
VALUES ($1, $2, $3, current_timestamp)
"#,
        )
        .bind(connection_id)
        .bind(setting.key)
        .bind(Json(setting.value))
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

async fn cancel_reconnect(
    tx: &mut PgConnection,
    connection_id: Uuid,
) -> Result<(), ConnectionError> {
    sqlx::query(
        r#"
DELETE FROM connection_discoveries
WHERE
    connection_id = $1
    AND (retry_at IS NOT NULL OR (retries > 0 AND NOT terminal))
"#,
    )
    .bind(connection_id)
    .execute(tx)
    .await?;
    Ok(())
}
