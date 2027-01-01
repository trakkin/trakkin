use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use sqlx::{FromRow, PgConnection};
use trakkin_provider_sdk::control::{SecretPatch, SecretValue};
use uuid::Uuid;

use super::{ConnectionError, ConnectionMasterKey, ConnectionStore};

const ENCRYPTION_VERSION: i32 = 1;

#[derive(FromRow)]
struct SecretRow {
    setting_key: String,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
    encryption_version: i32,
}

#[derive(FromRow)]
struct BoundSecret {
    connection_id: Uuid,
    secret_id: Uuid,
    setting_key: String,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
}

impl ConnectionStore {
    pub(super) async fn secrets(
        &self,
        tx: &mut PgConnection,
        connection_id: Uuid,
    ) -> Result<Vec<SecretValue>, ConnectionError> {
        let secrets: Vec<SecretRow> = sqlx::query_as(
            r#"
SELECT b.setting_key, s.nonce, s.ciphertext, s.encryption_version
FROM connection_secret_bindings b
JOIN encrypted_secrets s ON s.id = b.secret_id
WHERE b.connection_id = $1
ORDER BY b.setting_key
"#,
        )
        .bind(connection_id)
        .fetch_all(tx)
        .await?;
        secrets
            .into_iter()
            .map(|secret| {
                if secret.encryption_version != ENCRYPTION_VERSION {
                    return Err(ConnectionError::UnsupportedEncryptionVersion(
                        secret.encryption_version,
                    ));
                }
                Ok(SecretValue {
                    value: decrypt_secret(
                        &self.master_key,
                        connection_id,
                        &secret.setting_key,
                        &secret.nonce,
                        &secret.ciphertext,
                    )?,
                    key: secret.setting_key,
                })
            })
            .collect()
    }
}

pub(crate) async fn clear_connection_secrets(
    tx: &mut PgConnection,
    connection_id: Uuid,
) -> Result<(), ConnectionError> {
    let secret_ids: Vec<Uuid> = sqlx::query_scalar(
        r#"
DELETE FROM connection_secret_bindings
WHERE connection_id = $1
RETURNING secret_id
"#,
    )
    .bind(connection_id)
    .fetch_all(&mut *tx)
    .await?;
    delete_secrets(tx, &secret_ids).await
}

/// Deletes the secrets another master key encrypted and names the connections they belong to.
pub(crate) async fn remove_unreadable_secrets(
    tx: &mut PgConnection,
    master_key: &ConnectionMasterKey,
) -> Result<Vec<String>, ConnectionError> {
    let secrets: Vec<BoundSecret> = sqlx::query_as(
        r#"
SELECT b.connection_id, b.secret_id, b.setting_key, s.nonce, s.ciphertext
FROM connection_secret_bindings b
JOIN encrypted_secrets s ON s.id = b.secret_id
"#,
    )
    .fetch_all(&mut *tx)
    .await?;
    let (connection_ids, secret_ids): (Vec<_>, Vec<_>) = secrets
        .into_iter()
        .filter(|secret| {
            decrypt_secret(
                master_key,
                secret.connection_id,
                &secret.setting_key,
                &secret.nonce,
                &secret.ciphertext,
            )
            .is_err()
        })
        .map(|secret| (secret.connection_id, secret.secret_id))
        .unzip();
    sqlx::query("DELETE FROM connection_secret_bindings WHERE secret_id = any($1)")
        .bind(&secret_ids)
        .execute(&mut *tx)
        .await?;
    delete_secrets(tx, &secret_ids).await?;
    Ok(sqlx::query_scalar(
        "SELECT display_name FROM connections WHERE id = any($1) ORDER BY display_name",
    )
    .bind(&connection_ids)
    .fetch_all(tx)
    .await?)
}

/// Applies the patches and returns the new revision of the connection's secrets.
pub(super) async fn patch_secrets(
    tx: &mut PgConnection,
    master_key: &ConnectionMasterKey,
    connection_id: Uuid,
    patches: Vec<SecretPatch>,
) -> Result<i64, ConnectionError> {
    let revision = sqlx::query_scalar(
        r#"
UPDATE connections
SET secret_revision = secret_revision + 1
WHERE id = $1
RETURNING secret_revision
"#,
    )
    .bind(connection_id)
    .fetch_one(&mut *tx)
    .await?;
    for patch in patches {
        match patch {
            SecretPatch::Set { key, value } => {
                save_secret(tx, master_key, connection_id, SecretValue { key, value }).await?;
            }
            SecretPatch::Remove { key } => {
                let secret_ids: Vec<Uuid> = sqlx::query_scalar(
                    r#"
DELETE FROM connection_secret_bindings
WHERE connection_id = $1 AND setting_key = $2
RETURNING secret_id
"#,
                )
                .bind(connection_id)
                .bind(key)
                .fetch_all(&mut *tx)
                .await?;
                delete_secrets(tx, &secret_ids).await?;
            }
        }
    }
    Ok(revision)
}

pub(super) async fn save_secret(
    tx: &mut PgConnection,
    master_key: &ConnectionMasterKey,
    connection_id: Uuid,
    secret: SecretValue,
) -> Result<(), ConnectionError> {
    let previous: Vec<Uuid> = sqlx::query_scalar(
        r#"
SELECT secret_id
FROM connection_secret_bindings
WHERE connection_id = $1 AND setting_key = $2
FOR UPDATE
"#,
    )
    .bind(connection_id)
    .bind(&secret.key)
    .fetch_all(&mut *tx)
    .await?;
    let secret_id = crate::random_uuid()?;
    let (nonce, ciphertext) =
        encrypt_secret(master_key, connection_id, &secret.key, &secret.value)?;
    sqlx::query(
        r#"
INSERT INTO encrypted_secrets (
    id, nonce, ciphertext, encryption_version, created_at, updated_at
) VALUES ($1, $2, $3, $4, current_timestamp, current_timestamp)
"#,
    )
    .bind(secret_id)
    .bind(nonce)
    .bind(ciphertext)
    .bind(ENCRYPTION_VERSION)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        r#"
INSERT INTO connection_secret_bindings (
    connection_id, setting_key, secret_id, updated_at
) VALUES ($1, $2, $3, current_timestamp)
ON CONFLICT (connection_id, setting_key) DO UPDATE SET
    secret_id = excluded.secret_id,
    updated_at = excluded.updated_at
"#,
    )
    .bind(connection_id)
    .bind(secret.key)
    .bind(secret_id)
    .execute(&mut *tx)
    .await?;
    delete_secrets(tx, &previous).await
}

async fn delete_secrets(tx: &mut PgConnection, ids: &[Uuid]) -> Result<(), ConnectionError> {
    if !ids.is_empty() {
        sqlx::query("DELETE FROM encrypted_secrets WHERE id = any($1)")
            .bind(ids)
            .execute(tx)
            .await?;
    }
    Ok(())
}

pub(crate) fn encrypt_secret(
    master_key: &ConnectionMasterKey,
    connection_id: Uuid,
    setting_key: &str,
    plaintext: &[u8],
) -> Result<(Vec<u8>, Vec<u8>), ConnectionError> {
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
        .map_err(|_| ConnectionError::Encryption)?;
    Ok((nonce.to_vec(), ciphertext))
}

pub(crate) fn decrypt_secret(
    master_key: &ConnectionMasterKey,
    connection_id: Uuid,
    setting_key: &str,
    nonce: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>, ConnectionError> {
    let nonce = <&XNonce>::try_from(nonce).map_err(|_| ConnectionError::Decryption)?;
    let cipher = XChaCha20Poly1305::new((&master_key.0).into());
    cipher
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad: &secret_associated_data(connection_id, setting_key),
            },
        )
        .map_err(|_| ConnectionError::Decryption)
}

fn secret_associated_data(connection_id: Uuid, setting_key: &str) -> Vec<u8> {
    let mut data = Vec::with_capacity(16 + setting_key.len());
    data.extend_from_slice(connection_id.as_bytes());
    data.extend_from_slice(setting_key.as_bytes());
    data
}
