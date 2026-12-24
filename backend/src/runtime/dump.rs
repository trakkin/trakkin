use std::{path::Path, process::Stdio};

use sqlx::PgPool;
use thiserror::Error;

#[cfg(feature = "embedded-database")]
use crate::storage::database::{DATABASE_NAME, Engine, initialize_schema};
use crate::{
    services::providers::RESTORE_REFRESH_REQUIRED,
    storage::{
        auth::remove_unreadable_oidc,
        connections::{ConnectionMasterKey, ConnectionPersistenceError, remove_unreadable_secrets},
        database::DatabaseError,
    },
};

#[derive(Debug, Error)]
pub enum DumpError {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("dump I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Database(#[from] DatabaseError),
    #[error("dump database operation failed: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("credential check failed: {0}")]
    Credential(#[from] ConnectionPersistenceError),
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct RemovedCredentials {
    pub connections: Vec<String>,
    pub openid_connect: bool,
}

#[cfg(feature = "embedded-database")]
pub async fn create(directory: &Path, output: impl Into<Stdio>) -> Result<(), DumpError> {
    if !directory
        .join("postgres/data/global/pg_control")
        .try_exists()?
    {
        return Err(DumpError::Invalid(
            "there is no Trakkin database in this data directory",
        ));
    }
    let engine = match Engine::start(directory).await {
        Ok(engine) => Some(engine),
        Err(DatabaseError::Io(error)) if error.kind() == std::io::ErrorKind::WouldBlock => None,
        Err(error) => return Err(error.into()),
    };
    let mut command = Engine::command(directory, "pg_dump")?;
    // PostgreSQL also offers zstd, but doesn't write its checksum, so damage could go unnoticed.
    command
        .args(["--format=custom", "--compress=gzip", DATABASE_NAME])
        .stdout(output);
    let result = run(command, "PostgreSQL could not write the dump").await;
    if let Some(engine) = engine {
        engine.stop().await?;
    }
    result
}

#[cfg(feature = "embedded-database")]
pub async fn restore(
    directory: &Path,
    input: impl Into<Stdio>,
    master_key: &ConnectionMasterKey,
) -> Result<RemovedCredentials, DumpError> {
    let engine = Engine::start(directory)
        .await
        .map_err(|error| match error {
            DatabaseError::Io(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                DumpError::Invalid("Trakkin is using this data directory. Stop it first")
            }
            error => error.into(),
        })?;
    let result = replace(&engine, directory, input.into(), master_key).await;
    engine.stop().await?;
    result
}

#[cfg(feature = "embedded-database")]
async fn replace(
    engine: &Engine,
    directory: &Path,
    input: Stdio,
    master_key: &ConnectionMasterKey,
) -> Result<RemovedCredentials, DumpError> {
    let server = engine.connect("postgres").await?;
    drop_leftovers(&server).await?;
    sqlx::raw_sql("CREATE DATABASE trakkin_restore TEMPLATE template0")
        .execute(&server)
        .await?;
    let restored = load(engine, directory, input, master_key).await;
    if restored.is_ok() {
        let mut transaction = server.begin().await?;
        let replaces: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_database WHERE datname = $1)")
                .bind(DATABASE_NAME)
                .fetch_one(&mut *transaction)
                .await?;
        if replaces {
            sqlx::raw_sql("ALTER DATABASE trakkin RENAME TO trakkin_replaced")
                .execute(&mut *transaction)
                .await?;
        }
        sqlx::raw_sql("ALTER DATABASE trakkin_restore RENAME TO trakkin")
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
    }
    let dropped = drop_leftovers(&server).await;
    server.close().await;
    let removed = restored?;
    dropped?;
    Ok(removed)
}

#[cfg(feature = "embedded-database")]
async fn drop_leftovers(server: &PgPool) -> Result<(), sqlx::Error> {
    for statement in [
        "DROP DATABASE IF EXISTS trakkin_restore",
        "DROP DATABASE IF EXISTS trakkin_replaced",
    ] {
        sqlx::raw_sql(statement).execute(server).await?;
    }
    Ok(())
}

#[cfg(feature = "embedded-database")]
async fn load(
    engine: &Engine,
    directory: &Path,
    input: Stdio,
    master_key: &ConnectionMasterKey,
) -> Result<RemovedCredentials, DumpError> {
    let mut command = Engine::command(directory, "pg_restore")?;
    command
        .args([
            "--exit-on-error",
            "--no-owner",
            "--no-privileges",
            "--dbname=trakkin_restore",
        ])
        .stdin(input);
    run(
        command,
        "PostgreSQL could not load the dump. Your data is unchanged",
    )
    .await?;
    let pool = engine.connect("trakkin_restore").await?;
    let result = async {
        let recognized: bool =
            sqlx::query_scalar("SELECT to_regclass('public._sqlx_migrations') IS NOT NULL")
                .fetch_one(&pool)
                .await?;
        if !recognized {
            return Err(DumpError::Invalid(
                "this isn't a dump of a Trakkin database. Your data is unchanged",
            ));
        }
        initialize_schema(&pool)
            .await
            .map_err(|error| match error {
                DatabaseError::Migration(sqlx::migrate::MigrateError::VersionMissing(_)) => {
                    DumpError::Invalid(
                        "this dump comes from a newer version of Trakkin. Update Trakkin first. Your data is unchanged",
                    )
                }
                error => error.into(),
            })?;
        let removed = secure(&pool, master_key).await?;
        sqlx::raw_sql("ANALYZE").execute(&pool).await?;
        Ok(removed)
    }
    .await;
    pool.close().await;
    result
}

#[cfg(feature = "embedded-database")]
async fn run(mut command: tokio::process::Command, failure: &'static str) -> Result<(), DumpError> {
    let mut program = command.spawn()?;
    tokio::select! {
        status = program.wait() => {
            if status?.success() {
                Ok(())
            } else {
                Err(DumpError::Invalid(failure))
            }
        }
        () = super::entrypoint::shutdown_signal() => {
            program.kill().await?;
            Err(DumpError::Invalid("interrupted"))
        }
    }
}

#[cfg(not(feature = "embedded-database"))]
pub async fn create(_directory: &Path, _output: impl Into<Stdio>) -> Result<(), DumpError> {
    Err(DatabaseError::EmbeddedDatabaseDisabled.into())
}

#[cfg(not(feature = "embedded-database"))]
pub async fn restore(
    _directory: &Path,
    _input: impl Into<Stdio>,
    _master_key: &ConnectionMasterKey,
) -> Result<RemovedCredentials, DumpError> {
    Err(DatabaseError::EmbeddedDatabaseDisabled.into())
}

pub async fn secure(
    pool: &PgPool,
    master_key: &ConnectionMasterKey,
) -> Result<RemovedCredentials, DumpError> {
    let mut transaction = pool.begin().await?;
    sqlx::query(
        "UPDATE provider_sources SET restore_quarantined = TRUE, last_error = $1
",
    )
    .bind(RESTORE_REFRESH_REQUIRED)
    .execute(&mut *transaction)
    .await?;
    sqlx::raw_sql(
        r#"
DELETE FROM login_sessions;
DELETE FROM credential_key_state;
UPDATE connections SET status = 'unavailable'
WHERE status IN ('ready', 'pending');
UPDATE connection_discoveries
SET status = 'cancelled', finished_at = current_timestamp
WHERE NOT terminal;
UPDATE catalog_scans
SET status = 'failed', finished_at = current_timestamp,
    error = 'Restore interrupted the scan. Reconnect and scan again.'
WHERE status IN ('running', 'queued');
UPDATE catalog_source_updates SET restore_pending = TRUE;
UPDATE sync_policies
SET enabled = FALSE, revision = revision + 1,
    next_run_at = NULL, pending_at = NULL, pending_trigger = NULL
WHERE enabled;
DELETE FROM sync_deliveries;
UPDATE sync_writes
SET delivery_lease = NULL, status = 'uncertain',
    error = 'Sent before the dump. Check the destination before resuming.'
WHERE status IN ('dispatching', 'reading_back');
UPDATE sync_writes
SET delivery_lease = NULL, status = 'blocked',
    error = 'This plan predates the restore. Reconnect and preview again.'
WHERE status IN ('queued', 'review');
UPDATE sync_runs
SET status = 'failed', planning_lease = NULL, planning_until = NULL
WHERE status IN ('queued', 'planning', 'previewed', 'awaiting_review', 'applying');
"#,
    )
    .execute(&mut *transaction)
    .await?;
    let removed = RemovedCredentials {
        connections: remove_unreadable_secrets(&mut transaction, master_key).await?,
        openid_connect: remove_unreadable_oidc(&mut transaction, master_key).await?,
    };
    transaction.commit().await?;
    Ok(removed)
}

#[cfg(all(test, feature = "embedded-database"))]
mod tests {
    use std::{
        fs::{self, File},
        path::PathBuf,
    };

    use uuid::Uuid;

    use super::*;
    use crate::{
        models::auth::OWNER_ID,
        runtime::key_rotation,
        storage::{
            connections::{decrypt_secret, encrypt_secret},
            database::DatabaseRuntime,
        },
        testing::prepared_directory,
    };

    const KEY: [u8; 32] = [7; 32];

    async fn execute(directory: &Path, statement: &'static str) {
        let engine = Engine::start(directory).await.unwrap();
        let pool = engine.connect(DATABASE_NAME).await.unwrap();
        sqlx::raw_sql(statement).execute(&pool).await.unwrap();
        pool.close().await;
        engine.stop().await.unwrap();
    }

    async fn dump_after(directory: &Path, name: &str, statement: &'static str) -> PathBuf {
        let source = prepared_directory().await;
        execute(source.path(), statement).await;
        let file = directory.join(name);
        create(source.path(), File::create(&file).unwrap())
            .await
            .unwrap();
        file
    }

    async fn add_credentials(pool: &PgPool) -> (Uuid, Uuid) {
        let connection = Uuid::new_v4();
        let secret = Uuid::new_v4();
        let provider = Uuid::new_v4();
        let master_key = ConnectionMasterKey::new(KEY);
        sqlx::query(
            "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES (
    $1, $2, 'fixture', 'Fixture', 'ready',
    CURRENT_TIMESTAMP, CURRENT_TIMESTAMP
)
",
        )
        .bind(connection)
        .bind(OWNER_ID)
        .execute(pool)
        .await
        .unwrap();
        let (nonce, ciphertext) =
            encrypt_secret(&master_key, connection, "token", b"private").unwrap();
        sqlx::query(
            "INSERT INTO encrypted_secrets (
    id, nonce, ciphertext, encryption_version, created_at, updated_at
) VALUES ($1, $2, $3, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
",
        )
        .bind(secret)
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
        .bind(secret)
        .execute(pool)
        .await
        .unwrap();
        let (nonce, ciphertext) =
            encrypt_secret(&master_key, provider, "trakkin:oidc", b"{}").unwrap();
        sqlx::query(
            "INSERT INTO login_oidc (id, nonce, ciphertext) VALUES ($1, $2, $3)
",
        )
        .bind(provider)
        .bind(nonce)
        .bind(ciphertext)
        .execute(pool)
        .await
        .unwrap();
        (connection, secret)
    }

    async fn secret(directory: &Path, secret: Uuid) -> Option<(Vec<u8>, Vec<u8>)> {
        let database = DatabaseRuntime::start(directory).await.unwrap();
        let encrypted = sqlx::query_as(
            "SELECT nonce, ciphertext FROM encrypted_secrets WHERE id = $1
",
        )
        .bind(secret)
        .fetch_optional(&database.pool())
        .await
        .unwrap();
        database.shutdown().await.unwrap();
        encrypted
    }

    #[tokio::test]
    async fn a_restore_keeps_only_credentials_the_master_key_can_read() {
        let source = prepared_directory().await;
        let database = DatabaseRuntime::start(source.path()).await.unwrap();
        let (connection, identity) = add_credentials(&database.pool()).await;
        sqlx::query(
            "INSERT INTO credential_key_state (fingerprint) VALUES (sha256('earlier'))
",
        )
        .execute(&database.pool())
        .await
        .unwrap();
        let output = tempfile::tempdir().unwrap();
        let file = output.path().join("trakkin.dump");
        create(source.path(), File::create(&file).unwrap())
            .await
            .unwrap();
        database.shutdown().await.unwrap();

        let target = output.path().join("restored");
        let removed = restore(
            &target,
            File::open(&file).unwrap(),
            &ConnectionMasterKey::new([9; 32]),
        )
        .await
        .unwrap();
        assert_eq!(
            removed,
            RemovedCredentials {
                connections: vec!["Fixture".into()],
                openid_connect: true,
            }
        );
        assert!(secret(&target, identity).await.is_none());

        let removed = restore(
            &target,
            File::open(&file).unwrap(),
            &ConnectionMasterKey::new(KEY),
        )
        .await
        .unwrap();
        assert_eq!(removed, RemovedCredentials::default());
        fs::write(target.join("master.key"), KEY).unwrap();
        key_rotation::rotate(&target).await.unwrap();
        let next = key_rotation::read_key(&target.join("master.key")).unwrap();
        let (nonce, ciphertext) = secret(&target, identity).await.unwrap();
        assert_eq!(
            decrypt_secret(
                &ConnectionMasterKey::new(next),
                connection,
                "token",
                &nonce,
                &ciphertext
            )
            .unwrap(),
            b"private"
        );
    }

    #[tokio::test]
    async fn a_refused_dump_leaves_the_data_unchanged() {
        const NEWER: &str = "INSERT INTO _sqlx_migrations (
    version, description, success, checksum, execution_time
) VALUES (9999, 'newer', TRUE, '', 0)";

        let output = tempfile::tempdir().unwrap();
        let good = dump_after(output.path(), "good.dump", "SELECT 1").await;
        let newer = dump_after(output.path(), "newer.dump", NEWER).await;
        let foreign = dump_after(
            output.path(),
            "foreign.dump",
            "DROP SCHEMA public CASCADE; CREATE SCHEMA public; CREATE TABLE notes (body TEXT)",
        )
        .await;
        let text = output.path().join("text.dump");
        fs::write(&text, "not a dump").unwrap();
        let cut = output.path().join("cut.dump");
        let bytes = fs::read(&good).unwrap();
        fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();

        let directory = prepared_directory().await;
        execute(directory.path(), "CREATE TABLE kept (id INT)").await;
        let master_key = ConnectionMasterKey::new(KEY);
        for (file, reason) in [
            (text, "could not load the dump"),
            (cut, "could not load the dump"),
            (foreign, "isn't a dump of a Trakkin database"),
            (newer, "newer version of Trakkin"),
        ] {
            let error = restore(directory.path(), File::open(&file).unwrap(), &master_key)
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains(reason), "{}: {error}", file.display());
            execute(directory.path(), "SELECT id FROM kept").await;
        }

        execute(directory.path(), NEWER).await;
        assert!(DatabaseRuntime::start(directory.path()).await.is_err());
        restore(directory.path(), File::open(&good).unwrap(), &master_key)
            .await
            .unwrap();
        execute(directory.path(), "CREATE TABLE kept (id INT)").await;
    }

    #[tokio::test]
    async fn a_dump_needs_an_existing_database() {
        let directory = tempfile::tempdir().unwrap();
        assert!(create(directory.path(), Stdio::null()).await.is_err());
        assert_eq!(directory.path().read_dir().unwrap().count(), 0);
    }
}
