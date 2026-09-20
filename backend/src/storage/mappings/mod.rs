mod git;
mod install;
mod local;
mod neighborhood;
mod origins;
mod projection;
mod records;
mod resolution;
mod sources;
mod updates;

pub use resolution::ContentMappings;

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use trakkin_mappings_language::EVALUATION_REVISION;

use crate::error::{ApplicationError, ApplicationErrorCode};
use git::GitCache;
use resolution::Component;

const MAXIMUM_BATCH: usize = 1000;
const MAXIMUM_CONTENT_BYTES: usize = 2 * 1024 * 1024;
const WRITE_LOCK: i64 = 0x7472616b6d617073;
const FORMAT: &str = "trakkin:mappings:v1";

pub struct MappingStore {
    pool: PgPool,
    git: GitCache,
    local: PathBuf,
}

impl MappingStore {
    pub async fn open(pool: PgPool, data_directory: &Path) -> Result<Self, ApplicationError> {
        let store = Self {
            pool,
            git: GitCache::open(data_directory.join("mapping-repositories")).await?,
            local: data_directory.join("mappings.trk"),
        };
        let current: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM mapping_evaluation WHERE evaluator = $1)",
        )
        .bind(EVALUATION_REVISION)
        .fetch_one(&store.pool)
        .await
        .map_err(database_error)?;
        if !current {
            let mut transaction = store.begin_write().await?;
            for (source, _) in load_priorities(&mut transaction).await? {
                origins::rebuild(&mut transaction, &source).await?;
            }
            store.commit_write(transaction).await?;
        }
        store.refresh_local().await?;
        Ok(store)
    }

    pub async fn resolve_content(
        &self,
        roots: &[String],
    ) -> Result<ContentMappings, ApplicationError> {
        let mut transaction = self.begin_read().await?;
        let mappings = Component::content(&mut transaction, roots).await?;
        transaction.commit().await.map_err(database_error)?;
        Ok(mappings)
    }

    async fn begin_read(&self) -> Result<Transaction<'_, Postgres>, ApplicationError> {
        self.pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .await
            .map_err(database_error)
    }

    async fn begin_write(&self) -> Result<Transaction<'_, Postgres>, ApplicationError> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        lock_write(&mut transaction).await?;
        Ok(transaction)
    }

    async fn commit_write(
        &self,
        mut transaction: Transaction<'_, Postgres>,
    ) -> Result<(), ApplicationError> {
        projection::refresh(&mut transaction).await?;
        let priorities = load_priorities(&mut transaction).await?;
        let meaning = projection::semantic_revision(&mut transaction).await?;
        let revision = sha256(
            &serde_json::to_vec(&(FORMAT, EVALUATION_REVISION, priorities, meaning))
                .map_err(json_error)?,
        );
        sqlx::query(
            r#"
INSERT INTO mapping_evaluation (revision, evaluator) VALUES ($1, $2)
ON CONFLICT (singleton) DO UPDATE SET
    revision = excluded.revision, evaluator = excluded.evaluator
WHERE mapping_evaluation.revision <> excluded.revision
OR mapping_evaluation.evaluator <> excluded.evaluator
"#,
        )
        .bind(&revision)
        .bind(EVALUATION_REVISION)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        transaction.commit().await.map_err(database_error)
    }
}

async fn lock_write(connection: &mut PgConnection) -> Result<(), ApplicationError> {
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(WRITE_LOCK)
        .execute(connection)
        .await
        .map_err(database_error)?;
    Ok(())
}

async fn load_priorities(
    connection: &mut PgConnection,
) -> Result<Vec<(String, i64)>, ApplicationError> {
    sqlx::query_as("SELECT id, priority FROM mapping_sources ORDER BY id")
        .fetch_all(connection)
        .await
        .map_err(database_error)
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn json_error(error: serde_json::Error) -> ApplicationError {
    ApplicationError::internal(format!("Mapping data encoding failed: {error}"))
}

fn database_error(error: sqlx::Error) -> ApplicationError {
    ApplicationError::internal(format!("Mapping storage failed: {error}"))
}

fn invalid_request(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}
