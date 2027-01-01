mod editor;
mod git;
mod install;
mod local;
mod neighborhood;
mod projection;
mod query;
mod records;
mod resolution;
mod sources;
mod updates;

pub use resolution::ContentMappings;
pub use updates::MappingUpdates;

use std::path::Path;

use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, PgPool, Postgres, Transaction};
use trakkin_mappings_language::EVALUATION_REVISION;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::mappings::{
        MappingPage, MappingState, QueryMappings, ResolveMappingUnits, ResolvedMappings,
    },
};
use git::GitCache;
use neighborhood::MAX_CLAIMS;
use resolution::{Component, ComponentCache};

const MAX_BATCH: usize = 1000;
const MAX_CONTENT_BYTES: usize = 2 * 1024 * 1024;
const WRITE_LOCK: i64 = 0x7472616b6d617073;
const FORMAT: &str = "trakkin:mappings:v1";

pub struct MappingStore {
    cache: ComponentCache,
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
            cache: ComponentCache::default(),
        };
        let current: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM mapping_evaluation WHERE evaluator = $1)",
        )
        .bind(EVALUATION_REVISION)
        .fetch_one(&store.pool)
        .await
        .map_err(database_error)?;
        if !current {
            let tx = store.begin_write(None).await?;
            store.commit_write(tx).await?;
        }
        Ok(store)
    }

    pub async fn state(&self) -> Result<MappingState, ApplicationError> {
        let mut tx = self.begin_read().await?;
        let state = projection::state(&mut tx).await?;
        tx.commit().await.map_err(database_error)?;
        Ok(state)
    }

    pub async fn query(&self, query: QueryMappings) -> Result<MappingPage, ApplicationError> {
        let mut tx = self.begin_read().await?;
        let page = query::page(&mut tx, query).await?;
        tx.commit().await.map_err(database_error)?;
        Ok(page)
    }

    pub async fn resolve_content(
        &self,
        roots: &[String],
    ) -> Result<ContentMappings, ApplicationError> {
        let mut tx = self.begin_read().await?;
        let mappings = Component::content(&mut tx, roots, Some(&self.cache)).await?;
        tx.commit().await.map_err(database_error)?;
        Ok(mappings)
    }

    pub(crate) async fn resolve_in(
        tx: &mut PgConnection,
        roots: &[String],
    ) -> Result<ContentMappings, ApplicationError> {
        Component::content(tx, roots, None).await
    }

    pub async fn resolve_units(
        &self,
        command: ResolveMappingUnits,
    ) -> Result<ResolvedMappings, ApplicationError> {
        let mut tx = self.begin_read().await?;
        let state = projection::state(&mut tx).await?;
        state.check_fingerprint(command.expected_fingerprint.as_deref())?;
        let component =
            Component::load(&mut tx, &command.unit_keys, Some(&self.cache), MAX_CLAIMS).await?;
        tx.commit().await.map_err(database_error)?;
        Ok(component.units(command.unit_keys, state.fingerprint))
    }

    async fn begin_read(&self) -> Result<Transaction<'_, Postgres>, ApplicationError> {
        super::begin_read(&self.pool).await.map_err(database_error)
    }

    async fn begin_write(
        &self,
        expected: Option<&str>,
    ) -> Result<Transaction<'_, Postgres>, ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(database_error)?;
        lock_write(&mut tx).await?;
        if let Some(expected) = expected {
            projection::state(&mut tx)
                .await?
                .check_fingerprint(Some(expected))?;
        }
        Ok(tx)
    }

    async fn commit_write(
        &self,
        mut tx: Transaction<'_, Postgres>,
    ) -> Result<MappingState, ApplicationError> {
        let configuration = load_configuration(&mut tx).await?;
        let fingerprint = configuration_fingerprint(&configuration)?;
        let policies = configuration
            .iter()
            .map(|source| (source.id.clone(), source.priority, source.enabled))
            .collect::<Vec<_>>();
        let (meaning, records, rejected) = projection::refresh(&mut tx).await?;
        let revision = sha256(
            &serde_json::to_vec(&(FORMAT, EVALUATION_REVISION, policies, meaning))
                .map_err(json_error)?,
        );
        sqlx::query(
            r#"
INSERT INTO mapping_evaluation (
    revision, evaluator, fingerprint, records, rejected
)
VALUES ($1, $2, $3, $4, $5)
ON CONFLICT (singleton) DO UPDATE SET
    revision = excluded.revision, evaluator = excluded.evaluator,
    fingerprint = excluded.fingerprint,
    records = excluded.records,
    rejected = excluded.rejected
"#,
        )
        .bind(&revision)
        .bind(EVALUATION_REVISION)
        .bind(&fingerprint)
        .bind(records)
        .bind(rejected)
        .execute(&mut *tx)
        .await
        .map_err(database_error)?;
        let state = projection::state(&mut tx).await?;
        tx.commit().await.map_err(database_error)?;
        Ok(state)
    }
}

fn configuration_fingerprint(sources: &[SourceConfiguration]) -> Result<String, ApplicationError> {
    Ok(sha256(
        &serde_json::to_vec(&(FORMAT, sources)).map_err(json_error)?,
    ))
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
    tracing::error!(%error, "mapping data encoding failed");
    ApplicationError::internal("Trakkin could not read the mapping data.")
}

fn database_error(error: sqlx::Error) -> ApplicationError {
    if error
        .as_database_error()
        .and_then(|error| error.code())
        .is_some_and(|code| code == "40001")
    {
        return ApplicationError::new(
            ApplicationErrorCode::MappingsChanged,
            "The mappings or catalog changed. Refresh and try again.",
        );
    }
    error.into()
}

fn invalid_request(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}
