use std::{fs, io, path::Path};

use thiserror::Error;

pub const PENDING_KEY: &str = ".master-key-rotation";

#[derive(Debug, Error)]
pub enum KeyRotationError {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("key rotation I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error(transparent)]
    Database(#[from] crate::storage::database::DatabaseError),
    #[error("key rotation database operation failed: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("credential re-encryption failed: {0}")]
    Credential(#[from] crate::storage::connections::ConnectionPersistenceError),
    #[error("key generation failed: {0}")]
    Random(#[from] getrandom::Error),
}

#[cfg(feature = "embedded-database")]
pub async fn rotate(directory: &Path) -> Result<(), KeyRotationError> {
    if !directory.join("master.key").is_file()
        || !directory.join("postgres/data/global/pg_control").is_file()
    {
        return Err(KeyRotationError::Invalid(
            "an initialized managed instance is required",
        ));
    }
    let database = crate::storage::database::DatabaseRuntime::start(directory).await?;
    let result = rotate_store(directory, &database.pool()).await;
    let shutdown = database.shutdown().await;
    result?;
    shutdown?;
    Ok(())
}

#[cfg(not(feature = "embedded-database"))]
pub async fn rotate(_directory: &Path) -> Result<(), KeyRotationError> {
    Err(KeyRotationError::Invalid(
        "master-key rotation requires embedded PostgreSQL support",
    ))
}

#[cfg(feature = "embedded-database")]
async fn rotate_store(directory: &Path, pool: &sqlx::PgPool) -> Result<(), KeyRotationError> {
    rotate_store_with_publication(directory, pool, || Ok(())).await
}

#[cfg(feature = "embedded-database")]
async fn rotate_store_with_publication(
    directory: &Path,
    pool: &sqlx::PgPool,
    before_publish: impl FnOnce() -> Result<(), KeyRotationError>,
) -> Result<(), KeyRotationError> {
    use std::io::Write;

    use sha2::{Digest, Sha256};

    use crate::storage::connections::{ConnectionMasterKey, decrypt_secret, encrypt_secret};

    let old = read_key(&directory.join("master.key"))?;
    let pending = directory.join(PENDING_KEY);
    let next = if pending.try_exists()? {
        read_key(&pending)?
    } else {
        let mut bytes = [0_u8; 32];
        getrandom::fill(&mut bytes)?;
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        temporary.write_all(&bytes)?;
        temporary.as_file().sync_all()?;
        temporary
            .persist_noclobber(&pending)
            .map_err(|error| error.error)?;
        fs::File::open(directory)?.sync_all()?;
        bytes
    };
    let fingerprint = Sha256::digest(next).to_vec();
    let mut transaction = pool.begin().await?;
    sqlx::query("LOCK TABLE encrypted_secrets, connection_secret_bindings IN EXCLUSIVE MODE\n")
        .execute(&mut *transaction)
        .await?;
    let selected: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT fingerprint FROM credential_key_state WHERE singleton FOR UPDATE\n",
    )
    .fetch_optional(&mut *transaction)
    .await?;
    if selected.as_ref() != Some(&fingerprint) {
        if selected.is_some_and(|selected| selected != Sha256::digest(old).to_vec()) {
            return Err(KeyRotationError::Invalid(
                "persisted key does not match the database key",
            ));
        }
        let rows = sqlx::query_as::<_, (uuid::Uuid, uuid::Uuid, String, Vec<u8>, Vec<u8>, i32)>(
            "SELECT
    secret.id,
    binding.connection_id,
    binding.setting_key,
    secret.nonce,
    secret.ciphertext,
    secret.encryption_version
FROM encrypted_secrets secret
JOIN connection_secret_bindings binding ON binding.secret_id = secret.id
",
        )
        .fetch_all(&mut *transaction)
        .await?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM encrypted_secrets\n")
            .fetch_one(&mut *transaction)
            .await?;
        if usize::try_from(count).ok() != Some(rows.len()) {
            return Err(KeyRotationError::Invalid(
                "unbound credentials prevent safe key rotation",
            ));
        }
        let old_key = ConnectionMasterKey::new(old);
        let new_key = ConnectionMasterKey::new(next);
        crate::storage::auth::rotate_oidc(&mut transaction, &old_key, &new_key).await?;
        for (identity, connection, name, nonce, ciphertext, version) in rows {
            if version != 1 {
                return Err(KeyRotationError::Invalid(
                    "unsupported credential encryption format",
                ));
            }
            let plaintext = decrypt_secret(&old_key, connection, &name, &nonce, &ciphertext)?;
            let (nonce, ciphertext) = encrypt_secret(&new_key, connection, &name, &plaintext)?;
            sqlx::query("UPDATE encrypted_secrets SET nonce = $2, ciphertext = $3 WHERE id = $1\n")
                .bind(identity)
                .bind(nonce)
                .bind(ciphertext)
                .execute(&mut *transaction)
                .await?;
        }
        sqlx::query(
            "INSERT INTO credential_key_state (singleton, fingerprint) VALUES (TRUE, $1)
ON CONFLICT (singleton) DO UPDATE SET fingerprint = excluded.fingerprint
",
        )
        .bind(&fingerprint)
        .execute(&mut *transaction)
        .await?;
    }
    transaction.commit().await?;
    before_publish()?;
    fs::rename(&pending, directory.join("master.key"))?;
    fs::File::open(directory)?.sync_all()?;
    Ok(())
}

pub(super) fn read_key(path: &Path) -> io::Result<[u8; 32]> {
    use std::io::Read;

    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;

        use rustix::fs::OFlags;
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let mut file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() != 32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "master-key files must contain exactly 32 bytes",
        ));
    }
    let mut bytes = [0_u8; 32];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(all(test, feature = "embedded-database", unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use sqlx::PgPool;
    use uuid::Uuid;

    use super::*;
    use crate::{
        storage::{
            connections::{ConnectionMasterKey, ConnectionPersistenceError, decrypt_secret},
            database::DatabaseRuntime,
        },
        testing::{TestDatabase, add_credential, prepared_directory},
    };

    const KEY: &str = "master.key";
    const TOKEN: &[u8] = b"private-fixture-token";

    async fn encrypted(pool: &PgPool, secret: Uuid) -> (Vec<u8>, Vec<u8>) {
        sqlx::query_as("SELECT nonce, ciphertext FROM encrypted_secrets WHERE id = $1")
            .bind(secret)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    fn decrypt(
        key: [u8; 32],
        connection: Uuid,
        (nonce, ciphertext): &(Vec<u8>, Vec<u8>),
    ) -> Result<Vec<u8>, ConnectionPersistenceError> {
        let key = ConnectionMasterKey::new(key);
        decrypt_secret(&key, connection, "token", nonce, ciphertext)
    }

    #[tokio::test]
    async fn a_rotation_that_stopped_after_its_commit_continues_with_the_same_key() {
        let directory = prepared_directory().await;
        let root = directory.path();
        let database = DatabaseRuntime::start(root).await.unwrap();
        let pool = database.pool();
        let old = [7; 32];
        fs::write(root.join(KEY), old).unwrap();
        let (connection, secret) = add_credential(&pool, old, TOKEN).await;
        let stopped = rotate_store_with_publication(root, &pool, || {
            Err(KeyRotationError::Invalid(
                "injected key publication failure",
            ))
        });
        let error = stopped.await.unwrap_err();
        assert!(matches!(error, KeyRotationError::Invalid(_)));
        assert_eq!(fs::read(root.join(KEY)).unwrap(), old);
        let pending = read_key(&root.join(PENDING_KEY)).unwrap();
        let committed = encrypted(&pool, secret).await;
        assert!(decrypt(old, connection, &committed).is_err());
        assert_eq!(decrypt(pending, connection, &committed).unwrap(), TOKEN);

        rotate_store(root, &pool).await.unwrap();
        assert_eq!(read_key(&root.join(KEY)).unwrap(), pending);
        assert_eq!(encrypted(&pool, secret).await, committed);
        assert!(!root.join(PENDING_KEY).exists());
        let permissions = fs::metadata(root.join(KEY)).unwrap().permissions();
        assert_eq!(permissions.mode() & 0o777, 0o600);
        database.shutdown().await.unwrap();

        rotate(root).await.unwrap();
        let next = read_key(&root.join(KEY)).unwrap();
        assert_ne!(next, pending);
        let database = DatabaseRuntime::start(root).await.unwrap();
        let current = encrypted(&database.pool(), secret).await;
        assert_eq!(decrypt(next, connection, &current).unwrap(), TOKEN);
        database.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn an_unreadable_credential_stops_the_rotation_of_all_of_them() {
        let database = TestDatabase::create().await;
        let (root, pool) = (database.path(), &database.pool);
        let old = [9; 32];
        fs::write(root.join(KEY), old).unwrap();
        let (_, first) = add_credential(pool, old, TOKEN).await;
        let (_, second) = add_credential(pool, old, TOKEN).await;
        let original = encrypted(pool, first).await;
        let readable = encrypted(pool, second).await.1;
        let replace = async |ciphertext: &[u8]| {
            sqlx::query("UPDATE encrypted_secrets SET ciphertext = $2 WHERE id = $1")
                .bind(second)
                .bind(ciphertext)
                .execute(pool)
                .await
                .unwrap();
        };
        replace(b"invalid").await;
        assert!(rotate_store(root, pool).await.is_err());
        assert_eq!(encrypted(pool, first).await, original);
        assert_eq!(fs::read(root.join(KEY)).unwrap(), old);
        assert!(root.join(PENDING_KEY).is_file());
        replace(&readable).await;
        rotate_store(root, pool).await.unwrap();
        assert_ne!(encrypted(pool, first).await, original);
    }

    #[tokio::test]
    async fn rotation_rejects_an_uninitialized_instance() {
        let directory = tempfile::tempdir().unwrap();
        assert!(rotate(directory.path()).await.is_err());
        assert_eq!(directory.path().read_dir().unwrap().count(), 0);
    }
}
