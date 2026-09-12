mod sources;

use std::collections::BTreeMap;

use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use sqlx::{FromRow, PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::{ApplicationError, ApplicationErrorCode};

pub struct ConnectionMasterKey([u8; 32]);

pub struct PostgresConnectionRepository {
    pool: PgPool,
    master_key: ConnectionMasterKey,
}

pub struct CreateConnection {
    pub provider_id: String,
    pub display_name: String,
    pub settings: BTreeMap<String, String>,
    pub secrets: BTreeMap<String, String>,
}

#[derive(FromRow)]
pub struct ConnectionSummary {
    pub id: Uuid,
    pub provider_id: String,
    pub display_name: String,
    pub created_at: OffsetDateTime,
}

pub struct StoredConnection {
    pub provider_id: String,
    pub settings: BTreeMap<String, String>,
    pub secrets: BTreeMap<String, String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ConnectionPersistenceError {
    #[error("connection does not exist")]
    ConnectionNotFound,
    #[error("secret encryption failed")]
    Encryption,
    #[error("a stored secret cannot be decrypted with this master key")]
    Decryption,
    #[error("secure random generation failed: {0}")]
    Random(#[from] getrandom::Error),
    #[error("connection database operation failed: {0}")]
    Database(#[from] sqlx::Error),
}

#[derive(FromRow)]
struct SecretRow {
    setting_key: String,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
}

impl From<ConnectionPersistenceError> for ApplicationError {
    fn from(error: ConnectionPersistenceError) -> Self {
        if let ConnectionPersistenceError::ConnectionNotFound = error {
            return Self::new(ApplicationErrorCode::ConnectionNotFound, error.to_string());
        }
        tracing::error!(%error, "connection storage failed");
        Self::internal("connection storage failed")
    }
}

impl ConnectionMasterKey {
    pub fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    fn encrypt(
        &self,
        connection_id: Uuid,
        setting_key: &str,
        value: &str,
    ) -> Result<(Vec<u8>, Vec<u8>), ConnectionPersistenceError> {
        let mut nonce = [0; 24];
        getrandom::fill(&mut nonce)?;
        let nonce = XNonce::from(nonce);
        let ciphertext = XChaCha20Poly1305::new((&self.0).into())
            .encrypt(
                &nonce,
                Payload {
                    msg: value.as_bytes(),
                    aad: &associated_data(connection_id, setting_key),
                },
            )
            .map_err(|_| ConnectionPersistenceError::Encryption)?;
        Ok((nonce.to_vec(), ciphertext))
    }

    fn decrypt(
        &self,
        connection_id: Uuid,
        secret: &SecretRow,
    ) -> Result<String, ConnectionPersistenceError> {
        let nonce = <&XNonce>::try_from(secret.nonce.as_slice())
            .map_err(|_| ConnectionPersistenceError::Decryption)?;
        let value = XChaCha20Poly1305::new((&self.0).into())
            .decrypt(
                nonce,
                Payload {
                    msg: &secret.ciphertext,
                    aad: &associated_data(connection_id, &secret.setting_key),
                },
            )
            .map_err(|_| ConnectionPersistenceError::Decryption)?;
        String::from_utf8(value).map_err(|_| ConnectionPersistenceError::Decryption)
    }
}

impl PostgresConnectionRepository {
    pub fn new(pool: PgPool, master_key: ConnectionMasterKey) -> Self {
        Self { pool, master_key }
    }

    pub async fn create_connection(
        &self,
        command: CreateConnection,
    ) -> Result<ConnectionSummary, ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        let connection: ConnectionSummary = sqlx::query_as(
            "INSERT INTO connections (provider_id, display_name)
VALUES ($1, $2)
RETURNING id, provider_id, display_name, created_at",
        )
        .bind(command.provider_id)
        .bind(command.display_name)
        .fetch_one(&mut *transaction)
        .await?;
        self.insert_settings(
            &mut transaction,
            connection.id,
            command.settings,
            command.secrets,
        )
        .await?;
        transaction.commit().await?;
        Ok(connection)
    }

    pub async fn rename_connection(
        &self,
        id: Uuid,
        display_name: &str,
    ) -> Result<ConnectionSummary, ConnectionPersistenceError> {
        sqlx::query_as(
            "UPDATE connections
SET display_name = $2
WHERE id = $1
RETURNING id, provider_id, display_name, created_at
",
        )
        .bind(id)
        .bind(display_name)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ConnectionPersistenceError::ConnectionNotFound)
    }

    pub async fn replace_settings(
        &self,
        id: Uuid,
        settings: BTreeMap<String, String>,
        secrets: BTreeMap<String, String>,
    ) -> Result<(), ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        sqlx::query("SELECT id FROM connections WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or(ConnectionPersistenceError::ConnectionNotFound)?;
        sqlx::query("DELETE FROM connection_settings WHERE connection_id = $1")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        sqlx::query("DELETE FROM connection_secrets WHERE connection_id = $1")
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        self.insert_settings(&mut transaction, id, settings, secrets)
            .await?;
        transaction.commit().await?;
        Ok(())
    }

    async fn insert_settings(
        &self,
        db: &mut PgConnection,
        id: Uuid,
        settings: BTreeMap<String, String>,
        secrets: BTreeMap<String, String>,
    ) -> Result<(), ConnectionPersistenceError> {
        for (key, value) in settings {
            sqlx::query(
                "INSERT INTO connection_settings (connection_id, setting_key, value)
VALUES ($1, $2, $3)
",
            )
            .bind(id)
            .bind(key)
            .bind(value)
            .execute(&mut *db)
            .await?;
        }
        for (key, value) in secrets {
            let (nonce, ciphertext) = self.master_key.encrypt(id, &key, &value)?;
            sqlx::query(
                "INSERT INTO connection_secrets (connection_id, setting_key, nonce, ciphertext)
VALUES ($1, $2, $3, $4)
",
            )
            .bind(id)
            .bind(key)
            .bind(nonce)
            .bind(ciphertext)
            .execute(&mut *db)
            .await?;
        }
        Ok(())
    }

    pub async fn list_connections(
        &self,
    ) -> Result<Vec<ConnectionSummary>, ConnectionPersistenceError> {
        Ok(sqlx::query_as(
            "SELECT id, provider_id, display_name, created_at
FROM connections
ORDER BY created_at, id",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn load_connection(
        &self,
        id: Uuid,
    ) -> Result<StoredConnection, ConnectionPersistenceError> {
        let mut transaction = self.pool.begin().await?;
        let provider_id: String =
            sqlx::query_scalar("SELECT provider_id FROM connections WHERE id = $1 FOR SHARE")
                .bind(id)
                .fetch_optional(&mut *transaction)
                .await?
                .ok_or(ConnectionPersistenceError::ConnectionNotFound)?;
        let settings: BTreeMap<String, String> = sqlx::query_as::<_, (String, String)>(
            "SELECT setting_key, value FROM connection_settings WHERE connection_id = $1",
        )
        .bind(id)
        .fetch_all(&mut *transaction)
        .await?
        .into_iter()
        .collect();
        let rows: Vec<SecretRow> = sqlx::query_as(
            "SELECT
    setting_key,
    nonce,
    ciphertext
FROM connection_secrets
WHERE connection_id = $1",
        )
        .bind(id)
        .fetch_all(&mut *transaction)
        .await?;
        transaction.commit().await?;
        let mut secrets = BTreeMap::new();
        for row in rows {
            let value = self.master_key.decrypt(id, &row)?;
            secrets.insert(row.setting_key, value);
        }
        Ok(StoredConnection {
            provider_id,
            settings,
            secrets,
        })
    }

    pub async fn delete_connection(&self, id: Uuid) -> Result<(), ConnectionPersistenceError> {
        let deleted = sqlx::query("DELETE FROM connections WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(ConnectionPersistenceError::ConnectionNotFound);
        }
        Ok(())
    }
}

fn associated_data(connection_id: Uuid, setting_key: &str) -> Vec<u8> {
    [connection_id.as_bytes(), setting_key.as_bytes()].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_only_decrypts_for_its_own_connection_and_setting() {
        let key = ConnectionMasterKey::new([7; 32]);
        let connection = Uuid::from_u128(1);
        let (nonce, ciphertext) = key.encrypt(connection, "access_token", "secret").unwrap();
        let mut row = SecretRow {
            setting_key: "access_token".to_owned(),
            nonce,
            ciphertext,
        };
        assert_eq!(key.decrypt(connection, &row).unwrap(), "secret");
        assert!(key.decrypt(Uuid::from_u128(2), &row).is_err());
        assert!(
            ConnectionMasterKey::new([8; 32])
                .decrypt(connection, &row)
                .is_err()
        );
        row.setting_key = "server_url".to_owned();
        assert!(key.decrypt(connection, &row).is_err());
    }
}
