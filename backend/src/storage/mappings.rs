use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;
use trakkin_mappings_corpus::{Commit, Location};
use uuid::Uuid;

use crate::error::{ApplicationError, ApplicationErrorCode};

const CHECK_INTERVAL_MINUTES: i32 = 60;

#[derive(Clone)]
pub struct MappingStore(PgPool);

#[derive(Debug, thiserror::Error)]
pub enum MappingStoreError {
    #[error("mapping storage failed: {0}")]
    Database(#[from] sqlx::Error),
    #[error("mapping source does not exist")]
    SourceNotFound,
    #[error("this repository and branch are already a mapping source")]
    SourceExists,
}

#[derive(Debug, FromRow)]
pub struct MappingSource {
    pub id: Uuid,
    pub display_name: String,
    pub repository: String,
    pub branch: String,
    pub revision: Option<String>,
    pub mapping_count: i64,
    pub checked_at: Option<OffsetDateTime>,
    pub error: Option<String>,
}

impl From<MappingStoreError> for ApplicationError {
    fn from(error: MappingStoreError) -> Self {
        let code = match error {
            MappingStoreError::Database(error) => {
                tracing::error!(%error, "mapping storage failed");
                return Self::internal("mapping storage failed");
            }
            MappingStoreError::SourceNotFound => ApplicationErrorCode::MappingSourceNotFound,
            MappingStoreError::SourceExists => ApplicationErrorCode::MappingSourceExists,
        };
        Self::new(code, error.to_string())
    }
}

impl MappingSource {
    pub(crate) fn location(&self) -> Location {
        Location::recorded(self.repository.clone(), self.branch.clone())
    }
}

impl MappingStore {
    pub fn new(pool: PgPool) -> Self {
        Self(pool)
    }

    pub async fn sources(&self) -> Result<Vec<MappingSource>, MappingStoreError> {
        Ok(sqlx::query_as(
            r#"
SELECT
    id,
    display_name,
    repository,
    branch,
    revision,
    mapping_count,
    checked_at,
    error
FROM mapping_sources
ORDER BY created_at, id
"#,
        )
        .fetch_all(&self.0)
        .await?)
    }

    pub async fn source(&self, id: Uuid) -> Result<MappingSource, MappingStoreError> {
        let mut sources = self.sources().await?;
        sources.retain(|source| source.id == id);
        sources.pop().ok_or(MappingStoreError::SourceNotFound)
    }

    pub async fn add_source(
        &self,
        display_name: &str,
        location: &Location,
    ) -> Result<MappingSource, MappingStoreError> {
        let id: Option<Uuid> = sqlx::query_scalar(
            r#"
INSERT INTO mapping_sources (display_name, repository, branch)
VALUES ($1, $2, $3)
ON CONFLICT (repository, branch) DO NOTHING
RETURNING id
"#,
        )
        .bind(display_name)
        .bind(location.repository())
        .bind(location.branch())
        .fetch_optional(&self.0)
        .await?;
        self.source(id.ok_or(MappingStoreError::SourceExists)?)
            .await
    }

    pub async fn remove_source(&self, id: Uuid) -> Result<(), MappingStoreError> {
        let removed = sqlx::query("DELETE FROM mapping_sources WHERE id = $1")
            .bind(id)
            .execute(&self.0)
            .await?;
        if removed.rows_affected() == 0 {
            return Err(MappingStoreError::SourceNotFound);
        }
        Ok(())
    }

    pub async fn request_check(&self, id: Uuid) -> Result<(), MappingStoreError> {
        let requested =
            sqlx::query("UPDATE mapping_sources SET next_check_at = now() WHERE id = $1")
                .bind(id)
                .execute(&self.0)
                .await?;
        if requested.rows_affected() == 0 {
            return Err(MappingStoreError::SourceNotFound);
        }
        Ok(())
    }

    pub async fn due_source(&self) -> Result<Option<MappingSource>, MappingStoreError> {
        let id: Option<Uuid> = sqlx::query_scalar(
            r#"
SELECT id
FROM mapping_sources
WHERE next_check_at <= now()
ORDER BY next_check_at
LIMIT 1
"#,
        )
        .fetch_optional(&self.0)
        .await?;
        match id {
            Some(id) => Ok(Some(self.source(id).await?)),
            None => Ok(None),
        }
    }

    // A failed check keeps the mappings of the last revision that could be read.
    pub async fn record_check(
        &self,
        id: Uuid,
        outcome: Result<(&Commit, usize), &str>,
    ) -> Result<(), MappingStoreError> {
        let (current, error) = match outcome {
            Ok(current) => (Some(current), None),
            Err(error) => (None, Some(error)),
        };
        sqlx::query(
            r#"
UPDATE mapping_sources
SET
    revision = coalesce($2, revision),
    mapping_count = coalesce($3, mapping_count),
    error = $4,
    checked_at = now(),
    next_check_at = now() + make_interval(mins => $5)
WHERE id = $1
"#,
        )
        .bind(id)
        .bind(current.map(|(revision, _)| revision.as_str()))
        .bind(current.map(|(_, mappings)| mappings as i64))
        .bind(error)
        .bind(CHECK_INTERVAL_MINUTES)
        .execute(&self.0)
        .await?;
        Ok(())
    }
}
