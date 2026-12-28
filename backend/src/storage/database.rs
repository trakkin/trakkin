#[cfg(feature = "embedded-database")]
use std::{
    fs::{self, OpenOptions, TryLockError},
    io::{Read, Write},
};
use std::{path::Path, time::Duration};

#[cfg(feature = "embedded-database")]
use postgresql_archive::{VersionReq, configuration::theseus};
#[cfg(feature = "embedded-database")]
use postgresql_embedded::{PostgreSQL, Settings};
use sqlx::{PgPool, migrate::Migrator, postgres::PgPoolOptions};
use thiserror::Error;
#[cfg(feature = "embedded-database")]
use tokio::process::Command;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[cfg(feature = "embedded-database")]
pub(crate) const DATABASE_NAME: &str = "trakkin";
#[cfg(feature = "embedded-database")]
const DATABASE_USER: &str = "trakkin";
#[cfg(feature = "embedded-database")]
const POSTGRESQL_BOOTSTRAP_USER: &str = "postgres";
#[cfg(feature = "embedded-database")]
const POSTGRESQL_ARCHIVE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/postgresql.tar.gz"));
#[cfg(feature = "embedded-database")]
const POSTGRESQL_VERSION: &str = env!("TRAKKIN_APP_POSTGRESQL_VERSION");
#[cfg(feature = "embedded-database")]
const ENGINE_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

pub struct DatabaseRuntime {
    pool: PgPool,
    #[cfg(feature = "embedded-database")]
    engine: Option<Engine>,
}

#[cfg(feature = "embedded-database")]
pub(crate) struct Engine {
    postgresql: Box<PostgreSQL>,
    storage_lock: fs::File,
}

#[derive(Debug, Error)]
pub enum DatabaseError {
    #[cfg(feature = "embedded-database")]
    #[error("PostgreSQL archive error: {0}")]
    Archive(#[from] postgresql_archive::Error),
    #[cfg(feature = "embedded-database")]
    #[error("embedded PostgreSQL error: {0}")]
    Embedded(#[from] postgresql_embedded::Error),
    #[cfg(not(feature = "embedded-database"))]
    #[error("TRAKKIN_APP_DATABASE_URL is required unless the embedded-database feature is enabled")]
    EmbeddedDatabaseDisabled,
    #[error("data directory is in use")]
    InUse,
    #[error("database I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("database migration failed: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("database connection error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("database credential generation failed: {0}")]
    Random(#[from] getrandom::Error),
}

#[cfg(feature = "embedded-database")]
impl Engine {
    pub(crate) async fn start(data_directory: &Path) -> Result<Self, DatabaseError> {
        let storage_lock = lock_directory(data_directory)?;
        tracing::debug!(database.mode = "embedded", "starting database");
        let root = data_directory.join("postgres");
        fs::create_dir_all(&root).inspect_err(|_| {
            tracing::error!(
                database.mode = "embedded",
                database.stage = "prepare_storage",
                "database startup failed"
            );
        })?;
        let root = root.canonicalize().inspect_err(|_| {
            tracing::error!(
                database.mode = "embedded",
                database.stage = "prepare_storage",
                "database startup failed"
            );
        })?;
        let runtimes = root.join("runtime");
        let runtime_directory = engine_directory(data_directory);
        let data_directory = root.join("data");
        let password_file = root.join("password");
        let pgpass_file = root.join(".pgpass");

        if !runtime_directory.try_exists()? {
            fs::create_dir_all(&runtimes)?;
            let staging = tempfile::Builder::new()
                .prefix(".postgres-install-")
                .tempdir_in(&runtimes)?;
            let engine = staging.path().join("engine");
            postgresql_archive::extract(theseus::URL, &POSTGRESQL_ARCHIVE.to_vec(), &engine)
                .await
                .inspect_err(|_| {
                    tracing::error!(
                        database.mode = "embedded",
                        database.stage = "install_engine",
                        "database startup failed"
                    );
                })?;
            wait_for_engine_executable(&engine.join("bin/postgres"), ENGINE_PROBE_TIMEOUT).await?;
            fs::rename(engine, &runtime_directory)?;
        } else {
            wait_for_engine_executable(
                &runtime_directory.join("bin/postgres"),
                ENGINE_PROBE_TIMEOUT,
            )
            .await?;
        }

        let password = load_or_create_password(&password_file).inspect_err(|_| {
            tracing::error!(
                database.mode = "embedded",
                database.stage = "prepare_credentials",
                "database startup failed"
            );
        })?;
        let mut postgresql = PostgreSQL::new(Settings {
            releases_url: theseus::URL.into(),
            version: VersionReq::STAR,
            installation_dir: runtime_directory,
            trust_installation_dir: true,
            data_dir: data_directory,
            password_file: pgpass_file,
            host: "127.0.0.1".into(),
            port: 0,
            username: DATABASE_USER.into(),
            password,
            temporary: false,
            timeout: Some(Duration::from_secs(30)),
            configuration: [
                ("fsync", "on"),
                ("max_wal_size", "128MB"),
                ("wal_compression", "on"),
                ("listen_addresses", "127.0.0.1"),
                #[cfg(unix)]
                ("unix_socket_directories", ""),
            ]
            .map(|(name, value)| (name.into(), value.into()))
            .into(),
            socket_dir: None,
        });
        postgresql.setup().await.inspect_err(|_| {
            tracing::error!(
                database.mode = "embedded",
                database.stage = "setup_engine",
                "database startup failed"
            );
        })?;
        postgresql.start().await.inspect_err(|_| {
            tracing::error!(
                database.mode = "embedded",
                database.stage = "start_engine",
                "database startup failed"
            );
        })?;

        Ok(Self {
            postgresql: Box::new(postgresql),
            storage_lock,
        })
    }

    pub(crate) fn command(data_directory: &Path, program: &str) -> std::io::Result<Command> {
        let root = data_directory.join("postgres");
        let server = fs::read_to_string(root.join("data/postmaster.pid"))?;
        let port = server
            .lines()
            .nth(3)
            .ok_or_else(|| std::io::Error::other("PostgreSQL is still starting"))?;
        let mut command = Command::new(engine_directory(data_directory).join("bin").join(program));
        command
            .env("PGHOST", "127.0.0.1")
            .env("PGPORT", port)
            .env("PGUSER", POSTGRESQL_BOOTSTRAP_USER)
            .env("PGPASSWORD", fs::read_to_string(root.join("password"))?)
            .kill_on_drop(true);
        Ok(command)
    }

    pub(crate) async fn connect(&self, database_name: &str) -> Result<PgPool, DatabaseError> {
        let mut settings = self.postgresql.settings().clone();
        settings.username = POSTGRESQL_BOOTSTRAP_USER.to_owned();
        Ok(PgPool::connect(&settings.url(database_name)).await?)
    }

    pub(crate) async fn stop(self) -> Result<(), DatabaseError> {
        self.postgresql.stop().await.inspect_err(|_| {
            tracing::error!(
                database.mode = "embedded",
                database.stage = "stop_engine",
                "database shutdown failed"
            );
        })?;
        self.storage_lock.unlock()?;
        Ok(())
    }
}

impl DatabaseRuntime {
    #[cfg(feature = "embedded-database")]
    pub async fn start(data_directory: &Path) -> Result<Self, DatabaseError> {
        let engine = Engine::start(data_directory).await?;
        let postgresql = &engine.postgresql;
        let pool_result = async {
            if !postgresql.database_exists(DATABASE_NAME).await? {
                postgresql.create_database(DATABASE_NAME).await?;
            }
            let bootstrap_pool = engine.connect(DATABASE_NAME).await?;
            provision_role(&bootstrap_pool, &postgresql.settings().password).await?;
            initialize_schema(&bootstrap_pool)
                .await
                .inspect_err(|error| {
                    tracing::error!(
                        database.mode = "embedded",
                        database.stage = "initialize_schema",
                        error.message = %error,
                        "database schema initialization failed"
                    );
                })?;
            grant_application_access(&bootstrap_pool).await?;
            bootstrap_pool.close().await;
            let pool = PgPoolOptions::new()
                .max_connections(10)
                .acquire_timeout(Duration::from_secs(5))
                .connect(&postgresql.settings().url(DATABASE_NAME))
                .await?;
            Ok::<_, DatabaseError>(pool)
        }
        .await;

        match pool_result {
            Ok(pool) => {
                tracing::info!(database.mode = "embedded", "database ready");
                Ok(Self {
                    pool,
                    engine: Some(engine),
                })
            }
            Err(error) => {
                tracing::error!(
                    database.mode = "embedded",
                    database.stage = "provision",
                    "database startup failed"
                );
                let _ = engine.stop().await;
                Err(error)
            }
        }
    }

    #[cfg(not(feature = "embedded-database"))]
    pub async fn start(_data_directory: &Path) -> Result<Self, DatabaseError> {
        Err(DatabaseError::EmbeddedDatabaseDisabled)
    }

    pub async fn connect(database_url: &str) -> Result<Self, DatabaseError> {
        tracing::debug!(database.mode = "external", "connecting to database");
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .acquire_timeout(Duration::from_secs(5))
            .connect(database_url)
            .await
            .inspect_err(|_| {
                tracing::error!(
                    database.mode = "external",
                    database.stage = "connect",
                    "database startup failed"
                );
            })?;
        initialize_schema(&pool).await.inspect_err(|error| {
            tracing::error!(
                database.mode = "external",
                database.stage = "initialize_schema",
                error.message = %error,
                "database schema initialization failed"
            );
        })?;
        tracing::info!(database.mode = "external", "database ready");
        Ok(Self {
            pool,
            #[cfg(feature = "embedded-database")]
            engine: None,
        })
    }

    #[cfg(feature = "embedded-database")]
    pub(crate) fn is_managed(&self) -> bool {
        self.engine.is_some()
    }

    #[cfg(not(feature = "embedded-database"))]
    pub(crate) fn is_managed(&self) -> bool {
        false
    }

    pub fn pool(&self) -> PgPool {
        self.pool.clone()
    }

    pub async fn shutdown(self) -> Result<(), DatabaseError> {
        let database_mode = if self.is_managed() {
            "embedded"
        } else {
            "external"
        };
        self.pool.close().await;
        #[cfg(feature = "embedded-database")]
        if let Some(engine) = self.engine {
            engine.stop().await?;
        }
        tracing::info!(database.mode = database_mode, "database stopped");
        Ok(())
    }
}

#[cfg(feature = "embedded-database")]
fn engine_directory(data_directory: &Path) -> std::path::PathBuf {
    data_directory
        .join("postgres/runtime")
        .join(POSTGRESQL_VERSION)
}

pub(crate) async fn initialize_schema(pool: &PgPool) -> Result<(), DatabaseError> {
    MIGRATOR.run(pool).await?;
    Ok(())
}

#[cfg(feature = "embedded-database")]
async fn provision_role(pool: &PgPool, password: &str) -> Result<(), DatabaseError> {
    let mut transaction = pool.begin().await?;
    sqlx::query(
        "DO $$
         BEGIN
             IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'trakkin') THEN
                 CREATE ROLE trakkin LOGIN;
             END IF;
         END
         $$
",
    )
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "ALTER ROLE trakkin NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION
",
    )
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "CREATE FUNCTION pg_temp.set_trakkin_password(new_password TEXT) RETURNS VOID
LANGUAGE plpgsql
AS $$
         BEGIN
             EXECUTE format('ALTER ROLE trakkin PASSWORD %L', new_password);
         END
         $$
",
    )
    .execute(&mut *transaction)
    .await?;
    sqlx::query(
        "SELECT pg_temp.set_trakkin_password($1)
",
    )
    .bind(password)
    .execute(&mut *transaction)
    .await?;
    transaction.commit().await?;
    Ok(())
}

#[cfg(feature = "embedded-database")]
async fn grant_application_access(pool: &PgPool) -> Result<(), DatabaseError> {
    for statement in [
        "GRANT CONNECT ON DATABASE trakkin TO trakkin",
        "GRANT USAGE ON SCHEMA public TO trakkin",
        "GRANT SELECT, INSERT, UPDATE, DELETE, MAINTAIN
         ON ALL TABLES IN SCHEMA public TO trakkin",
        "ALTER DEFAULT PRIVILEGES FOR ROLE postgres IN SCHEMA public
         GRANT SELECT, INSERT, UPDATE, DELETE, MAINTAIN ON TABLES TO trakkin",
    ] {
        sqlx::raw_sql(statement).execute(pool).await?;
    }
    Ok(())
}

#[cfg(feature = "embedded-database")]
fn lock_directory(directory: &Path) -> Result<fs::File, DatabaseError> {
    fs::create_dir_all(directory)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    let lock = options.open(directory.join(".lock"))?;
    lock.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => DatabaseError::InUse,
        TryLockError::Error(error) => error.into(),
    })?;
    Ok(lock)
}

#[cfg(feature = "embedded-database")]
fn load_or_create_password(path: &Path) -> Result<String, DatabaseError> {
    match OpenOptions::new().read(true).open(path) {
        Ok(mut file) => {
            let mut password = String::new();
            file.read_to_string(&mut password)?;
            Ok(password)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut bytes = [0_u8; 32];
            getrandom::fill(&mut bytes)?;
            let password = hex::encode(bytes);
            let mut temporary =
                tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
            temporary.write_all(password.as_bytes())?;
            temporary.as_file().sync_all()?;
            match temporary.persist_noclobber(path) {
                Ok(_) => Ok(password),
                Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    load_or_create_password(path)
                }
                Err(error) => Err(error.error.into()),
            }
        }
        Err(error) => Err(error.into()),
    }
}

#[cfg(feature = "embedded-database")]
async fn wait_for_engine_executable(
    executable: &Path,
    timeout: Duration,
) -> Result<(), std::io::Error> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let mut probe = Command::new(executable);
        probe
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        let status = tokio::time::timeout_at(deadline, probe.status())
            .await
            .map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "bundled PostgreSQL version probe timed out",
                )
            })?;
        match status {
            Ok(status) if status.success() => return Ok(()),
            Ok(_) => {
                return Err(std::io::Error::other(
                    "bundled PostgreSQL version probe failed",
                ));
            }
            Err(error) if cfg!(unix) && error.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(all(test, feature = "embedded-database"))]
mod tests {
    use std::time::Duration;

    use tempfile::tempdir;

    use crate::storage::database::{
        DATABASE_NAME, DatabaseRuntime, POSTGRESQL_BOOTSTRAP_USER, lock_directory,
    };

    #[cfg(unix)]
    #[tokio::test]
    async fn clean_shutdown_releases_storage_fence_even_if_a_descriptor_is_retained() {
        let directory = tempdir().unwrap();
        let database = DatabaseRuntime::start(directory.path()).await.unwrap();
        let retained = database
            .engine
            .as_ref()
            .unwrap()
            .storage_lock
            .try_clone()
            .unwrap();
        assert!(lock_directory(directory.path()).is_err());
        database.shutdown().await.unwrap();
        let reacquired = lock_directory(directory.path()).unwrap();
        drop(reacquired);
        drop(retained);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn engine_probe_waits_for_busy_executable_and_preserves_other_failures() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempdir().unwrap();
        let executable = directory.path().join("postgres");
        std::fs::write(&executable, b"#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let writer = std::fs::OpenOptions::new()
            .write(true)
            .open(&executable)
            .unwrap();
        let probe_path = executable.clone();
        let probe = tokio::spawn(async move {
            crate::storage::database::wait_for_engine_executable(
                &probe_path,
                Duration::from_secs(2),
            )
            .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        assert!(!probe.is_finished());
        drop(writer);
        probe.await.unwrap().unwrap();
        std::fs::remove_file(&executable).unwrap();
        let error = crate::storage::database::wait_for_engine_executable(
            &executable,
            Duration::from_secs(1),
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);

        std::fs::write(&executable, b"#!/bin/sh\nexec sleep 60\n").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let error = crate::storage::database::wait_for_engine_executable(
            &executable,
            Duration::from_millis(100),
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    }

    #[tokio::test]
    async fn fresh_external_database_url_initializes_schema() {
        let directory = tempdir().expect("temporary directory is created");
        let data_directory = directory.path().join("instance with spaces");
        let embedded = DatabaseRuntime::start(&data_directory)
            .await
            .expect("embedded database starts");
        let engine = embedded
            .engine
            .as_ref()
            .expect("start creates an embedded database");
        let mut settings = engine.postgresql.settings().clone();
        settings.username = POSTGRESQL_BOOTSTRAP_USER.to_owned();
        let bootstrap = engine
            .connect(DATABASE_NAME)
            .await
            .expect("bootstrap database connects");
        let bootstrap_helper_absent: bool = sqlx::query_scalar(
            "SELECT to_regprocedure('public.set_trakkin_password(text)') IS NULL
",
        )
        .fetch_one(&bootstrap)
        .await
        .unwrap();
        assert!(bootstrap_helper_absent);
        sqlx::query(
            "CREATE DATABASE trakkin_external
",
        )
        .execute(&bootstrap)
        .await
        .expect("fresh external database is created");
        bootstrap.close().await;

        let url = settings.url("trakkin_external");
        let (external, concurrent) = tokio::try_join!(
            DatabaseRuntime::connect(&url),
            DatabaseRuntime::connect(&url)
        )
        .expect("concurrent first opens share a migration ledger");
        concurrent.shutdown().await.unwrap();
        let defaults = sqlx::query("DELETE FROM provider_sources")
            .execute(&external.pool())
            .await
            .unwrap();
        assert_eq!(defaults.rows_affected(), 1);
        let durability: (String, String, String) = sqlx::query_as(
            r#"
SELECT
    current_setting('fsync') AS fsync,
    current_setting('synchronous_commit') AS synchronous_commit,
    current_setting('full_page_writes') AS full_page_writes
"#,
        )
        .fetch_one(&embedded.pool())
        .await
        .unwrap();
        assert_eq!(durability, ("on".into(), "on".into(), "on".into()));
        let addresses: String = sqlx::query_scalar(
            "SELECT current_setting('listen_addresses')
",
        )
        .fetch_one(&embedded.pool())
        .await
        .unwrap();
        assert_eq!(addresses, "127.0.0.1");
        let user_id = crate::models::auth::OWNER_ID;
        sqlx::query("UPDATE app_users SET name = 'Personal' WHERE id = $1")
            .bind(user_id)
            .execute(&external.pool())
            .await
            .unwrap();
        external.shutdown().await.expect("external pool shuts down");
        let reopened = DatabaseRuntime::connect(&url)
            .await
            .expect("same schema reopens");
        let name: String = sqlx::query_scalar("SELECT name FROM app_users WHERE id = $1")
            .bind(user_id)
            .fetch_one(&reopened.pool())
            .await
            .unwrap();
        assert_eq!(name, "Personal");
        let sources: i64 = sqlx::query_scalar("SELECT count(*) FROM provider_sources")
            .fetch_one(&reopened.pool())
            .await
            .unwrap();
        assert_eq!(sources, 0, "removing all sources must survive a restart");

        sqlx::query("UPDATE _sqlx_migrations SET checksum = $1")
            .bind(vec![0_u8; 48])
            .execute(&reopened.pool())
            .await
            .unwrap();
        assert!(matches!(
            DatabaseRuntime::connect(&url).await,
            Err(super::DatabaseError::Migration(_))
        ));
        let preserved: bool =
            sqlx::query_scalar("SELECT name = 'Personal' FROM app_users WHERE id = $1")
                .bind(user_id)
                .fetch_one(&reopened.pool())
                .await
                .unwrap();
        assert!(preserved);
        reopened.shutdown().await.unwrap();
        embedded
            .shutdown()
            .await
            .expect("embedded database shuts down");
        DatabaseRuntime::start(&data_directory)
            .await
            .expect("same embedded schema reopens")
            .shutdown()
            .await
            .unwrap();
    }
}
