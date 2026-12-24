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
    use crate::storage::connections::{ConnectionMasterKey, decrypt_secret, encrypt_secret};

    async fn credential(pool: &sqlx::PgPool, key: [u8; 32]) -> (uuid::Uuid, uuid::Uuid) {
        let connection = uuid::Uuid::new_v4();
        let identity = uuid::Uuid::new_v4();
        sqlx::query(
            "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES (
    $1, $2, 'fixture', 'Rotation fixture', 'ready',
    CURRENT_TIMESTAMP, CURRENT_TIMESTAMP
)
",
        )
        .bind(connection)
        .bind(crate::models::auth::OWNER_ID)
        .execute(pool)
        .await
        .unwrap();
        let (nonce, ciphertext) = encrypt_secret(
            &ConnectionMasterKey::new(key),
            connection,
            "token",
            b"private-fixture-token",
        )
        .unwrap();
        sqlx::query(
            "INSERT INTO encrypted_secrets (
    id, nonce, ciphertext, encryption_version, created_at, updated_at
) VALUES ($1, $2, $3, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
",
        )
        .bind(identity)
        .bind(nonce)
        .bind(ciphertext)
        .execute(pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO connection_secret_bindings (
    connection_id, setting_key, secret_id, updated_at
) VALUES ($1, 'token', $2, CURRENT_TIMESTAMP)
",
        )
        .bind(connection)
        .bind(identity)
        .execute(pool)
        .await
        .unwrap();
        (identity, connection)
    }

    async fn encrypted(pool: &sqlx::PgPool, identity: uuid::Uuid) -> (Vec<u8>, Vec<u8>) {
        sqlx::query_as("SELECT nonce, ciphertext FROM encrypted_secrets WHERE id = $1\n")
            .bind(identity)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn rotation_recovers_after_commit_without_reencrypting_and_can_rotate_again() {
        use std::os::unix::fs::PermissionsExt;

        let directory = crate::testing::prepared_directory().await;
        let database = crate::storage::database::DatabaseRuntime::start(directory.path())
            .await
            .unwrap();
        let pool = database.pool();
        let old = [7; 32];
        std::fs::write(directory.path().join("master.key"), old).unwrap();
        let (identity, connection) = credential(&pool, old).await;
        let error = crate::runtime::key_rotation::rotate_store_with_publication(
            directory.path(),
            &pool,
            || {
                Err(crate::runtime::key_rotation::KeyRotationError::Invalid(
                    "injected key publication failure",
                ))
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(
            error,
            crate::runtime::key_rotation::KeyRotationError::Invalid(_)
        ));
        assert_eq!(
            std::fs::read(directory.path().join("master.key")).unwrap(),
            old
        );
        let pending = crate::runtime::key_rotation::read_key(
            &directory
                .path()
                .join(crate::runtime::key_rotation::PENDING_KEY),
        )
        .unwrap();
        let committed = encrypted(&pool, identity).await;
        assert!(
            decrypt_secret(
                &ConnectionMasterKey::new(old),
                connection,
                "token",
                &committed.0,
                &committed.1
            )
            .is_err()
        );
        assert_eq!(
            decrypt_secret(
                &ConnectionMasterKey::new(pending),
                connection,
                "token",
                &committed.0,
                &committed.1
            )
            .unwrap(),
            b"private-fixture-token"
        );
        crate::runtime::key_rotation::rotate_store(directory.path(), &pool)
            .await
            .unwrap();
        assert_eq!(
            crate::runtime::key_rotation::read_key(&directory.path().join("master.key")).unwrap(),
            pending
        );
        assert_eq!(encrypted(&pool, identity).await, committed);
        assert!(
            !directory
                .path()
                .join(crate::runtime::key_rotation::PENDING_KEY)
                .exists()
        );
        assert_eq!(
            std::fs::metadata(directory.path().join("master.key"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        database.shutdown().await.unwrap();
        crate::runtime::key_rotation::rotate(directory.path())
            .await
            .unwrap();
        let next =
            crate::runtime::key_rotation::read_key(&directory.path().join("master.key")).unwrap();
        assert_ne!(next, pending);
        let database = crate::storage::database::DatabaseRuntime::start(directory.path())
            .await
            .unwrap();
        let current = encrypted(&database.pool(), identity).await;
        assert_eq!(
            decrypt_secret(
                &ConnectionMasterKey::new(next),
                connection,
                "token",
                &current.0,
                &current.1
            )
            .unwrap(),
            b"private-fixture-token"
        );
        database.shutdown().await.unwrap();
        let backup = tempfile::tempdir().unwrap();
        let archive = backup.path().join("rotated.tar");
        crate::runtime::backup::create(directory.path(), &archive).unwrap();
        let restored = backup.path().join("restored");
        crate::runtime::backup::restore(&archive, &restored).unwrap();
        assert_eq!(
            crate::runtime::key_rotation::read_key(&restored.join("master.key")).unwrap(),
            next
        );
        let database = crate::storage::database::DatabaseRuntime::start(&restored)
            .await
            .unwrap();
        let current = encrypted(&database.pool(), identity).await;
        assert_eq!(
            decrypt_secret(
                &ConnectionMasterKey::new(next),
                connection,
                "token",
                &current.0,
                &current.1
            )
            .unwrap(),
            b"private-fixture-token"
        );
        database.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn failed_decryption_rolls_back_every_credential_and_preserves_recovery_key() {
        let directory = crate::testing::prepared_directory().await;
        let database = crate::storage::database::DatabaseRuntime::start(directory.path())
            .await
            .unwrap();
        let pool = database.pool();
        let old = [9; 32];
        std::fs::write(directory.path().join("master.key"), old).unwrap();
        let (first, _) = credential(&pool, old).await;
        let (second, _) = credential(&pool, old).await;
        let original = encrypted(&pool, first).await;
        let repair = encrypted(&pool, second).await;
        sqlx::query("UPDATE encrypted_secrets SET ciphertext = $2 WHERE id = $1\n")
            .bind(second)
            .bind(b"invalid".as_slice())
            .execute(&pool)
            .await
            .unwrap();
        assert!(
            crate::runtime::key_rotation::rotate_store(directory.path(), &pool)
                .await
                .is_err()
        );
        assert_eq!(encrypted(&pool, first).await, original);
        assert_eq!(
            std::fs::read(directory.path().join("master.key")).unwrap(),
            old
        );
        assert!(
            directory
                .path()
                .join(crate::runtime::key_rotation::PENDING_KEY)
                .is_file()
        );
        let state: i64 = sqlx::query_scalar("SELECT count(*) FROM credential_key_state\n")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(state, 0);
        sqlx::query("UPDATE encrypted_secrets SET nonce = $2, ciphertext = $3 WHERE id = $1\n")
            .bind(second)
            .bind(repair.0)
            .bind(repair.1)
            .execute(&pool)
            .await
            .unwrap();
        crate::runtime::key_rotation::rotate_store(directory.path(), &pool)
            .await
            .unwrap();
        database.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn rotation_rejects_an_uninitialized_instance() {
        let directory = tempfile::tempdir().unwrap();
        assert!(
            crate::runtime::key_rotation::rotate(directory.path())
                .await
                .is_err()
        );
        assert!(!directory.path().join("postgres").exists());
        assert!(
            !directory
                .path()
                .join(crate::runtime::key_rotation::PENDING_KEY)
                .exists()
        );
    }
}
