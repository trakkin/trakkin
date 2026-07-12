use std::{fs::DirBuilder, io, os::unix::fs::DirBuilderExt, path::Path, time::Duration};

use postgresql_embedded::{PostgreSQL, SettingsBuilder, VersionReq};
use sqlx::{PgPool, migrate::Migrator, postgres::PgPoolOptions};

use crate::files;

static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

const DATABASE_NAME: &str = "trakkin";
const POSTGRESQL_VERSION: &str = "=18.4.0";

pub struct DatabaseRuntime {
    pool: PgPool,
    postgresql: PostgreSQL,
}

#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    #[error("PostgreSQL could not be started: {0}")]
    Embedded(#[from] postgresql_embedded::Error),
    #[error("database I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("database migration failed: {0}")]
    Migration(#[from] sqlx::migrate::MigrateError),
    #[error("database connection failed: {0}")]
    Sqlx(#[from] sqlx::Error),
}

impl DatabaseRuntime {
    pub async fn start(data_directory: &Path) -> Result<Self, DatabaseError> {
        let root = data_directory.join("postgres");
        // PostgreSQL writes a copy of the password with default permissions.
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)?;
        let root = root.canonicalize()?;
        let password = files::load_or_create_secret(&root.join("password"))?;
        let settings = SettingsBuilder::new()
            .version(VersionReq::parse(POSTGRESQL_VERSION).expect("the version is valid"))
            .data_dir(root.join("data"))
            .password_file(root.join(".pgpass"))
            .password(hex::encode(password))
            .host("127.0.0.1")
            .temporary(false)
            .config("fsync", "on")
            .config("listen_addresses", "127.0.0.1")
            .config("unix_socket_directories", "")
            .timeout(Some(Duration::from_secs(30)))
            .build();

        let mut postgresql = PostgreSQL::new(settings);
        postgresql.setup().await?;
        postgresql.start().await?;
        match open(&postgresql).await {
            Ok(pool) => Ok(Self { pool, postgresql }),
            Err(error) => {
                let _ = postgresql.stop().await;
                Err(error)
            }
        }
    }

    pub fn pool(&self) -> PgPool {
        self.pool.clone()
    }

    pub async fn shutdown(self) -> Result<(), DatabaseError> {
        self.pool.close().await;
        self.postgresql.stop().await?;
        Ok(())
    }
}

async fn open(postgresql: &PostgreSQL) -> Result<PgPool, DatabaseError> {
    if !postgresql.database_exists(DATABASE_NAME).await? {
        postgresql.create_database(DATABASE_NAME).await?;
    }
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&postgresql.settings().url(DATABASE_NAME))
        .await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}
