use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use sqlx::{FromRow, Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{ConnectionMasterKey, ConnectionPersistenceError, PostgresConnectionRepository};
use crate::adapters::contract::{AdapterSecret, AdapterSecretPatch};

const ENCRYPTION_VERSION: i32 = 1;

#[derive(FromRow)]
struct SecretRow {
    setting_key: String,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
    encryption_version: i32,
}

impl PostgresConnectionRepository {
    pub(super) async fn read_secrets(
        &self,
        transaction: &mut Transaction<'_, Postgres>,
        connection_id: Uuid,
    ) -> Result<Vec<AdapterSecret>, ConnectionPersistenceError> {
        sqlx::query_as::<_, SecretRow>(
            "SELECT
    bindings.setting_key, secrets.nonce, secrets.ciphertext,
    secrets.encryption_version
FROM connection_secret_bindings AS bindings
INNER JOIN encrypted_secrets AS secrets ON secrets.id = bindings.secret_id
WHERE bindings.connection_id = $1
ORDER BY bindings.setting_key
",
        )
        .bind(connection_id)
        .fetch_all(&mut **transaction)
        .await?
        .into_iter()
        .map(|row| {
            if row.encryption_version != ENCRYPTION_VERSION {
                return Err(ConnectionPersistenceError::UnsupportedEncryptionVersion(
                    row.encryption_version,
                ));
            }
            Ok(AdapterSecret {
                value: decrypt_secret(
                    &self.master_key,
                    connection_id,
                    &row.setting_key,
                    &row.nonce,
                    &row.ciphertext,
                )?,
                key: row.setting_key,
            })
        })
        .collect::<Result<_, ConnectionPersistenceError>>()
    }
}

pub(crate) async fn clear_connection_secrets(
    transaction: &mut Transaction<'_, Postgres>,
    connection_id: Uuid,
) -> Result<(), ConnectionPersistenceError> {
    let secret_ids = sqlx::query_scalar::<_, Uuid>(
        "DELETE FROM connection_secret_bindings
WHERE connection_id = $1
RETURNING secret_id
",
    )
    .bind(connection_id)
    .fetch_all(&mut **transaction)
    .await?;
    if !secret_ids.is_empty() {
        sqlx::query(
            "DELETE FROM encrypted_secrets WHERE id = ANY($1)
",
        )
        .bind(&secret_ids)
        .execute(&mut **transaction)
        .await?;
    }
    Ok(())
}

pub(crate) async fn remove_unreadable_secrets(
    transaction: &mut Transaction<'_, Postgres>,
    master_key: &ConnectionMasterKey,
) -> Result<Vec<String>, ConnectionPersistenceError> {
    let secrets = sqlx::query_as::<_, (Uuid, Uuid, String, Vec<u8>, Vec<u8>)>(
        "SELECT
    bindings.connection_id, bindings.secret_id, bindings.setting_key,
    secrets.nonce, secrets.ciphertext
FROM connection_secret_bindings AS bindings
INNER JOIN encrypted_secrets AS secrets ON secrets.id = bindings.secret_id
",
    )
    .fetch_all(&mut **transaction)
    .await?;
    let (connection_ids, secret_ids): (Vec<_>, Vec<_>) = secrets
        .into_iter()
        .filter(|(connection_id, _, setting_key, nonce, ciphertext)| {
            decrypt_secret(master_key, *connection_id, setting_key, nonce, ciphertext).is_err()
        })
        .map(|(connection_id, secret_id, ..)| (connection_id, secret_id))
        .unzip();
    sqlx::query(
        "DELETE FROM connection_secret_bindings WHERE secret_id = ANY($1)
",
    )
    .bind(&secret_ids)
    .execute(&mut **transaction)
    .await?;
    sqlx::query(
        "DELETE FROM encrypted_secrets WHERE id = ANY($1)
",
    )
    .bind(&secret_ids)
    .execute(&mut **transaction)
    .await?;
    Ok(sqlx::query_scalar(
        "SELECT display_name FROM connections WHERE id = ANY($1) ORDER BY display_name
",
    )
    .bind(&connection_ids)
    .fetch_all(&mut **transaction)
    .await?)
}

pub(super) async fn apply_secret_patches(
    transaction: &mut Transaction<'_, Postgres>,
    master_key: &ConnectionMasterKey,
    connection_id: Uuid,
    patches: Vec<AdapterSecretPatch>,
    updated_at: OffsetDateTime,
) -> Result<i64, ConnectionPersistenceError> {
    let revision = sqlx::query_scalar(
        r#"
UPDATE connections
SET secret_revision = secret_revision + 1
WHERE id = $1
RETURNING secret_revision
"#,
    )
    .bind(connection_id)
    .fetch_one(&mut **transaction)
    .await?;
    for patch in patches {
        match patch {
            AdapterSecretPatch::Set { key, value } => {
                set_secret(
                    transaction,
                    master_key,
                    connection_id,
                    key,
                    value,
                    updated_at,
                )
                .await?;
            }
            AdapterSecretPatch::Remove { key } => {
                let secret_id = sqlx::query_scalar::<_, Uuid>(
                    "DELETE FROM connection_secret_bindings
WHERE connection_id = $1 AND setting_key = $2
RETURNING secret_id
",
                )
                .bind(connection_id)
                .bind(key)
                .fetch_optional(&mut **transaction)
                .await?;
                if let Some(secret_id) = secret_id {
                    sqlx::query(
                        "DELETE FROM encrypted_secrets WHERE id = $1
",
                    )
                    .bind(secret_id)
                    .execute(&mut **transaction)
                    .await?;
                }
            }
        }
    }
    Ok(revision)
}

pub(super) async fn set_secret(
    transaction: &mut Transaction<'_, Postgres>,
    master_key: &ConnectionMasterKey,
    connection_id: Uuid,
    key: String,
    value: Vec<u8>,
    updated_at: OffsetDateTime,
) -> Result<(), ConnectionPersistenceError> {
    let previous_secret_id = sqlx::query_scalar::<_, Uuid>(
        "SELECT secret_id
FROM connection_secret_bindings
WHERE connection_id = $1 AND setting_key = $2
FOR UPDATE
",
    )
    .bind(connection_id)
    .bind(&key)
    .fetch_optional(&mut **transaction)
    .await?;
    let secret_id = crate::random_uuid()?;
    let (nonce, ciphertext) = encrypt_secret(master_key, connection_id, &key, &value)?;
    sqlx::query(
        "INSERT INTO encrypted_secrets (
    id, nonce, ciphertext, encryption_version, created_at, updated_at
) VALUES ($1, $2, $3, $4, $5, $5)
",
    )
    .bind(secret_id)
    .bind(nonce)
    .bind(ciphertext)
    .bind(ENCRYPTION_VERSION)
    .bind(updated_at)
    .execute(&mut **transaction)
    .await?;
    sqlx::query(
        "INSERT INTO connection_secret_bindings (
    connection_id, setting_key, secret_id, updated_at
) VALUES ($1, $2, $3, $4)
ON CONFLICT (connection_id, setting_key) DO UPDATE SET
    secret_id = excluded.secret_id,
    updated_at = excluded.updated_at
",
    )
    .bind(connection_id)
    .bind(key)
    .bind(secret_id)
    .bind(updated_at)
    .execute(&mut **transaction)
    .await?;
    if let Some(previous_secret_id) = previous_secret_id {
        sqlx::query(
            "DELETE FROM encrypted_secrets WHERE id = $1
",
        )
        .bind(previous_secret_id)
        .execute(&mut **transaction)
        .await?;
    }
    Ok(())
}

pub(crate) fn encrypt_secret(
    master_key: &ConnectionMasterKey,
    connection_id: Uuid,
    setting_key: &str,
    plaintext: &[u8],
) -> Result<(Vec<u8>, Vec<u8>), ConnectionPersistenceError> {
    let mut nonce = [0_u8; 24];
    getrandom::fill(&mut nonce)?;
    let cipher = XChaCha20Poly1305::new((&master_key.0).into());
    let nonce = XNonce::from(nonce);
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad: &secret_associated_data(connection_id, setting_key),
            },
        )
        .map_err(|_| ConnectionPersistenceError::Encryption)?;
    Ok((nonce.to_vec(), ciphertext))
}

pub(crate) fn decrypt_secret(
    master_key: &ConnectionMasterKey,
    connection_id: Uuid,
    setting_key: &str,
    nonce: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, ConnectionPersistenceError> {
    let nonce =
        <&XNonce>::try_from(nonce).map_err(|_| ConnectionPersistenceError::InvalidNonceLength)?;
    let cipher = XChaCha20Poly1305::new((&master_key.0).into());
    cipher
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad: &secret_associated_data(connection_id, setting_key),
            },
        )
        .map_err(|_| ConnectionPersistenceError::Decryption)
}

fn secret_associated_data(connection_id: Uuid, setting_key: &str) -> Vec<u8> {
    let mut data = Vec::with_capacity(16 + setting_key.len());
    data.extend_from_slice(connection_id.as_bytes());
    data.extend_from_slice(setting_key.as_bytes());
    data
}
