use sqlx::FromRow;

use super::{ApplicationError, MappingStore, database_error, git::Update, install, lock_write};

const CHECK_INTERVAL_MINUTES: i32 = 60;

#[derive(FromRow)]
struct DueSource {
    id: String,
    repository: String,
    branch: String,
    revision: Option<String>,
}

impl MappingStore {
    pub async fn check_next(&self) -> Result<bool, ApplicationError> {
        self.refresh_local().await?;
        let due = sqlx::query_as::<_, DueSource>(
            "SELECT id, repository, branch, revision
FROM mapping_sources
WHERE next_check_at <= now()
ORDER BY next_check_at, id
LIMIT 1
",
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(database_error)?;
        let Some(source) = due else {
            return Ok(false);
        };
        let fetched = self
            .git
            .fetch(
                &source.id,
                &source.repository,
                &source.branch,
                source.revision.as_deref(),
            )
            .await;
        let checked = match fetched {
            Ok(Some(update)) => self.install(&source.id, update).await,
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        if let Err(error) = &checked {
            tracing::warn!(
                source = %source.id,
                %error,
                "mapping Git update failed; retaining last valid mappings"
            );
        }
        self.record_check(&source.id, checked.err()).await?;
        Ok(true)
    }

    async fn install(&self, source: &str, mut update: Update) -> Result<(), ApplicationError> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        install::stage(&mut transaction, &mut update).await?;
        lock_write(&mut transaction).await?;
        install::apply(&mut transaction, source, &update).await?;
        self.commit_write(transaction).await?;
        tracing::info!(
            source,
            revision = %update.revision,
            complete = update.complete,
            "mapping Git revision applied"
        );
        Ok(())
    }

    async fn record_check(
        &self,
        source: &str,
        error: Option<ApplicationError>,
    ) -> Result<(), ApplicationError> {
        let recorded = sqlx::query(
            "UPDATE mapping_sources SET
    checked_at = now(),
    next_check_at = now() + make_interval(mins => $2),
    error = $3
WHERE id = $1
",
        )
        .bind(source)
        .bind(CHECK_INTERVAL_MINUTES)
        .bind(error.map(|error| error.message))
        .execute(&self.pool)
        .await
        .map_err(database_error)?;
        if recorded.rows_affected() == 0 {
            self.git.discard(source).await;
        }
        Ok(())
    }
}
