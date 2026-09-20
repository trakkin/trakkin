use super::{MappingStore, database_error, git, invalid_request};
use crate::{
    error::ApplicationError,
    models::mappings::{AddMappingSource, MappingSource},
};

const MAXIMUM_GIT_SOURCES: i64 = 32;

impl MappingStore {
    pub async fn sources(&self) -> Result<Vec<MappingSource>, ApplicationError> {
        sqlx::query_as(
            "SELECT
    id,
    display_name,
    repository,
    branch,
    revision,
    (
        SELECT count(*) FROM mapping_origins
        WHERE source_id = mapping_sources.id
    ) AS mapping_count,
    checked_at,
    error
FROM mapping_sources
WHERE kind = 'git'
ORDER BY priority
",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(database_error)
    }

    pub async fn source(&self, id: &str) -> Result<MappingSource, ApplicationError> {
        self.sources()
            .await?
            .into_iter()
            .find(|source| source.id == id)
            .ok_or_else(unknown_source)
    }

    pub async fn add_source(
        &self,
        command: AddMappingSource,
    ) -> Result<MappingSource, ApplicationError> {
        let name = command.display_name.trim();
        if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
            return Err(invalid_request(
                "source name must contain 1 to 128 bytes without control characters",
            ));
        }
        let repository = git::normalize_url(&command.repository, &command.branch)?;
        let mut transaction = self.begin_write().await?;
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM mapping_sources WHERE kind = 'git'")
                .fetch_one(&mut *transaction)
                .await
                .map_err(database_error)?;
        if count >= MAXIMUM_GIT_SOURCES {
            return Err(invalid_request(&format!(
                "at most {MAXIMUM_GIT_SOURCES} Git mapping sources are supported"
            )));
        }
        let id = crate::random_uuid()?.to_string();
        sqlx::query(
            "INSERT INTO mapping_sources (
    id, display_name, kind, repository, branch, next_check_at
) VALUES ($1, $2, 'git', $3, $4, now())
",
        )
        .bind(&id)
        .bind(name)
        .bind(repository)
        .bind(&command.branch)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        self.commit_write(transaction).await?;
        self.source(&id).await
    }

    pub async fn request_check(&self, id: &str) -> Result<(), ApplicationError> {
        let requested = sqlx::query(
            "UPDATE mapping_sources
SET next_check_at = now()
WHERE id = $1 AND kind = 'git'
",
        )
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(database_error)?;
        if requested.rows_affected() == 0 {
            return Err(unknown_source());
        }
        Ok(())
    }

    pub async fn remove_source(&self, id: &str) -> Result<(), ApplicationError> {
        let mut transaction = self.begin_write().await?;
        sqlx::query(
            "INSERT INTO mapping_invalidations (claim_id)
SELECT claim_id FROM mapping_origins WHERE source_id = $1
ON CONFLICT DO NOTHING
",
        )
        .bind(id)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        let removed = sqlx::query("DELETE FROM mapping_sources WHERE id = $1 AND kind = 'git'")
            .bind(id)
            .execute(&mut *transaction)
            .await
            .map_err(database_error)?;
        if removed.rows_affected() == 0 {
            return Err(unknown_source());
        }
        self.commit_write(transaction).await?;
        self.git.discard(id).await;
        Ok(())
    }
}

fn unknown_source() -> ApplicationError {
    invalid_request("mapping source does not exist")
}
