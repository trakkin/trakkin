mod codec;
mod error;
mod secrets;
mod sources;

pub use error::ConnectionPersistenceError;

use std::collections::HashMap;

use serde_json::Value;
use sqlx::{FromRow, PgPool, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    adapters::contract::AdapterSetting,
    models::catalog::Source,
    services::connections::{
        ConnectionDirectoryEntry, ConnectionStatus, ConnectionSummary, CreateConnection,
        MarkConnectionUnavailable, ReconfigureConnection, RenameConnection, StoredConnection,
        validate_named_values,
    },
};
use codec::{decode_value, encode_value};
use secrets::{apply_secret_patches, clear_connection_secrets, set_secret};

#[derive(Clone)]
pub struct ConnectionMasterKey([u8; 32]);

#[derive(Clone)]
pub struct PostgresConnectionRepository {
    pool: PgPool,
    master_key: ConnectionMasterKey,
}

#[derive(FromRow)]
struct StoredConnectionRow {
    provider_id: String,
    status: String,
}

#[derive(FromRow)]
struct SettingRow {
    setting_key: String,
    value: Value,
}

#[derive(FromRow)]
struct ConnectionSummaryRow {
    id: Uuid,
    provider_id: String,
    display_name: String,
    status: String,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

pub(crate) async fn connection_exists(
    pool: &PgPool,
    connection: Uuid,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM connections WHERE id = $1)")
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
        Self { pool, master_key }
    }

    pub(crate) async fn require_connection(
        &self,
        connection: Uuid,
    ) -> Result<(), ConnectionPersistenceError> {
        if !connection_exists(&self.pool, connection).await? {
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
        sqlx::query(
            "INSERT INTO connections (
    id, provider_id, display_name, status, created_at, updated_at
) VALUES ($1, $2, $3, 'pending', $4, $4)
ON CONFLICT (id) DO UPDATE SET
    provider_id = excluded.provider_id,
    display_name = excluded.display_name,
    status = 'pending',
    updated_at = excluded.updated_at
",
        )
        .bind(command.connection_id)
        .bind(&command.provider_id)
        .bind(&command.display_name)
        .bind(command.created_at)
        .execute(&mut *transaction)
        .await?;
        sqlx::query(
            "DELETE FROM connection_settings WHERE connection_id = $1
",
        )
        .bind(command.connection_id)
        .execute(&mut *transaction)
        .await?;
        for setting in command.settings {
            sqlx::query(
                "INSERT INTO connection_settings (
    connection_id, setting_key, value, updated_at
) VALUES ($1, $2, $3, $4)
",
            )
            .bind(command.connection_id)
            .bind(setting.key)
            .bind(encode_value(setting.value))
            .bind(command.created_at)
            .execute(&mut *transaction)
            .await?;
        }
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
            "SELECT provider_id, status
FROM connections
WHERE id = $1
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
        let settings = sqlx::query_as::<_, SettingRow>(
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
        .map(|row| {
            Ok(AdapterSetting {
                key: row.setting_key,
                value: decode_value(row.value)?,
            })
        })
        .collect::<Result<_, ConnectionPersistenceError>>()?;
        let secrets = self.read_secrets(&mut transaction, connection_id).await?;
        let stored = StoredConnection {
            connection_id,
            provider_id: connection.provider_id,
            status: parse_connection_status(&connection.status)?,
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
WHERE id = $2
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
    id, provider_id, display_name, status, created_at, updated_at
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

    pub async fn directory(
        &self,
    ) -> Result<Vec<ConnectionDirectoryEntry>, ConnectionPersistenceError> {
        let mut sources = HashMap::<_, Vec<_>>::new();
        for source in sqlx::query_as::<_, Source>(
            "SELECT id, connection_id, display_name
FROM sources
WHERE removed_at IS NULL
ORDER BY display_name, id
",
        )
        .fetch_all(&self.pool)
        .await?
        {
            sources
                .entry(source.connection_id)
                .or_default()
                .push(source);
        }
        Ok(self
            .list_connections()
            .await?
            .into_iter()
            .map(|connection| ConnectionDirectoryEntry {
                sources: sources
                    .remove(&connection.connection_id)
                    .unwrap_or_default(),
                connection,
            })
            .collect())
    }

    pub async fn get_connection_summary(
        &self,
        connection_id: Uuid,
    ) -> Result<Option<ConnectionSummary>, ConnectionPersistenceError> {
        sqlx::query_as::<_, ConnectionSummaryRow>(
            "SELECT
    id, provider_id, display_name, status, created_at, updated_at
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
    id, provider_id, display_name, status, created_at, updated_at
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

    pub async fn delete_connection(
        &self,
        connection_id: Uuid,
    ) -> Result<(), ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        lock_connection(&mut transaction, connection_id).await?;
        clear_connection_secrets(&mut transaction, connection_id).await?;
        sqlx::query(
            "DELETE FROM connections WHERE id = $1
",
        )
        .bind(connection_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn reconfigure_connection(
        &self,
        command: ReconfigureConnection,
    ) -> Result<ConnectionSummary, ConnectionPersistenceError> {
        command.validate()?;
        let mut transaction = self.pool.begin().await?;
        lock_connection(&mut transaction, command.connection_id).await?;
        sqlx::query(
            "DELETE FROM connection_settings WHERE connection_id = $1
",
        )
        .bind(command.connection_id)
        .execute(&mut *transaction)
        .await?;
        for setting in command.settings {
            sqlx::query(
                "INSERT INTO connection_settings (
    connection_id, setting_key, value, updated_at
) VALUES ($1, $2, $3, $4)
",
            )
            .bind(command.connection_id)
            .bind(setting.key)
            .bind(encode_value(setting.value))
            .bind(command.reconfigured_at)
            .execute(&mut *transaction)
            .await?;
        }
        apply_secret_patches(
            &mut transaction,
            &self.master_key,
            command.connection_id,
            command.secret_patches,
            command.reconfigured_at,
        )
        .await?;
        let summary = sqlx::query_as::<_, ConnectionSummaryRow>(
            "UPDATE connections
SET
    status = 'pending',
    execution_revision = execution_revision + 1,
    updated_at = $1
WHERE id = $2
RETURNING
    id, provider_id, display_name, status, created_at, updated_at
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
            connection_id: self.id,
            provider_id: self.provider_id,
            display_name: self.display_name,
            status: parse_connection_status(&self.status)?,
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
        _ => Err(ConnectionPersistenceError::InvalidConnection),
    }
}

async fn lock_connection(
    transaction: &mut Transaction<'_, Postgres>,
    id: Uuid,
) -> Result<(), ConnectionPersistenceError> {
    sqlx::query_scalar::<_, Uuid>(
        r#"
SELECT id
FROM connections
WHERE id = $1
FOR UPDATE
"#,
    )
    .bind(id)
    .fetch_optional(&mut **transaction)
    .await?
    .ok_or(ConnectionPersistenceError::ConnectionNotFound)?;
    Ok(())
}
