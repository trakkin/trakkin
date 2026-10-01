mod git;
mod install;
mod local;
mod neighborhood;
mod origins;
mod projection;
mod query;
mod records;
mod resolution;
mod sources;
mod updates;

pub use resolution::ContentMappings;
pub use updates::MappingUpdates;

use std::{collections::BTreeSet, path::Path};

use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, PgPool, Postgres, Transaction};
use trakkin_mappings_language::EVALUATION_REVISION;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::mappings::{
        MappingPage, MappingStateSnapshot, QueryMappings, ResolveMappingUnits, ResolvedMappings,
    },
};
use git::GitCache;
use resolution::Component;

const MAXIMUM_BATCH: usize = 1000;
const MAXIMUM_CONTENT_BYTES: usize = 2 * 1024 * 1024;
const WRITE_LOCK: i64 = 0x7472616b6d617073;
const FORMAT: &str = "trakkin:mappings:v1";

pub struct MappingStore {
    pool: PgPool,
    git: GitCache,
}

#[derive(serde::Serialize, FromRow)]
struct SourceConfiguration {
    id: String,
    priority: i64,
    display_name: String,
    url: Option<String>,
    branch: Option<String>,
    revision: Option<String>,
    check_interval_minutes: Option<i32>,
    enabled: bool,
}

impl MappingStore {
    pub async fn open(pool: PgPool, repositories: &Path) -> Result<Self, ApplicationError> {
        let store = Self {
            pool,
            git: GitCache::open(repositories.to_owned()).await?,
        };
        let current: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM mapping_evaluation WHERE evaluator = $1)",
        )
        .bind(EVALUATION_REVISION)
        .fetch_one(&store.pool)
        .await
        .map_err(database_error)?;
        if !current {
            let mut transaction = store.begin_write(None).await?;
            for source in load_configuration(&mut transaction).await? {
                origins::rebuild(&mut transaction, &source.id).await?;
            }
            store.commit_write(transaction).await?;
        }
        Ok(store)
    }

    pub async fn state(&self) -> Result<MappingStateSnapshot, ApplicationError> {
        let mut transaction = self.begin_read().await?;
        let state = projection::state(&mut transaction).await?;
        transaction.commit().await.map_err(database_error)?;
        Ok(state)
    }

    pub async fn query(&self, query: QueryMappings) -> Result<MappingPage, ApplicationError> {
        let mut transaction = self.begin_read().await?;
        let page = query::page(&mut transaction, query).await?;
        transaction.commit().await.map_err(database_error)?;
        Ok(page)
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

    pub async fn resolve_units(
        &self,
        command: ResolveMappingUnits,
    ) -> Result<ResolvedMappings, ApplicationError> {
        let mut transaction = self.begin_read().await?;
        let state = projection::state(&mut transaction).await?;
        state.check_fingerprint(command.expected_fingerprint.as_deref())?;
        let component = Component::load(&mut transaction, &command.unit_keys).await?;
        transaction.commit().await.map_err(database_error)?;
        Ok(component.units(command.unit_keys, state.fingerprint))
    }

    pub async fn mapped(
        &self,
        references: &[String],
    ) -> Result<BTreeSet<String>, ApplicationError> {
        let mapped: Vec<String> = sqlx::query_scalar(
            r#"
SELECT reference
FROM unnest($1::TEXT[]) AS reference
WHERE EXISTS (
    SELECT 1
    FROM mapping_endpoints e
    JOIN mapping_claims USING (source_id, claim_id)
    WHERE
        e.reference_hash = mapping_reference_hash(reference)
        AND e.reference = reference
)
"#,
        )
        .bind(references)
        .fetch_all(&self.pool)
        .await
        .map_err(database_error)?;
        Ok(mapped.into_iter().collect())
    }

    async fn begin_read(&self) -> Result<Transaction<'_, Postgres>, ApplicationError> {
        self.pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .await
            .map_err(database_error)
    }

    async fn begin_write(
        &self,
        expected: Option<&str>,
    ) -> Result<Transaction<'_, Postgres>, ApplicationError> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        lock_write(&mut transaction).await?;
        if let Some(expected) = expected {
            projection::state(&mut transaction)
                .await?
                .check_fingerprint(Some(expected))?;
        }
        Ok(transaction)
    }

    async fn commit_write(
        &self,
        mut transaction: Transaction<'_, Postgres>,
    ) -> Result<MappingStateSnapshot, ApplicationError> {
        projection::refresh(&mut transaction).await?;
        let configuration = load_configuration(&mut transaction).await?;
        let meaning = projection::semantic_revision(&mut transaction).await?;
        let policies = configuration
            .iter()
            .map(|source| (&source.id, source.priority, source.enabled))
            .collect::<Vec<_>>();
        let revision = sha256(
            &serde_json::to_vec(&(FORMAT, EVALUATION_REVISION, policies, meaning))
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
        let state = projection::snapshot(&mut transaction, &configuration).await?;
        transaction.commit().await.map_err(database_error)?;
        Ok(state)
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

async fn load_configuration(
    connection: &mut PgConnection,
) -> Result<Vec<SourceConfiguration>, ApplicationError> {
    sqlx::query_as(
        r#"
SELECT
    id,
    priority,
    display_name,
    url,
    branch,
    revision,
    check_interval_minutes,
    enabled
FROM mapping_sources
ORDER BY id
"#,
    )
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
    if error
        .as_database_error()
        .and_then(|error| error.code())
        .is_some_and(|code| code == "40001")
    {
        return ApplicationError::new(
            ApplicationErrorCode::MappingsChanged,
            "Mapping or native catalog context changed; refresh before retrying",
        );
    }
    ApplicationError::internal(format!("Mapping storage failed: {error}"))
}

fn invalid_request(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}
