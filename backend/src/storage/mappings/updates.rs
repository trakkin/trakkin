use std::{collections::BTreeMap, convert::Infallible, sync::Arc, time::Duration};

use futures_util::StreamExt;
use sqlx::{FromRow, PgConnection};
use time::OffsetDateTime;
use tokio::sync::watch;

use super::{ApplicationError, MappingStore, database_error, git::Update, install, lock_write};

const CLAIM_RENEWAL: Duration = Duration::from_secs(60);

#[derive(FromRow)]
struct DueSource {
    id: String,
    generation: i64,
    url: String,
    branch: String,
    check_interval_minutes: Option<i32>,
    revision: Option<String>,
    consecutive_failures: i32,
}

#[derive(Clone)]
pub struct MappingUpdates {
    store: Arc<MappingStore>,
    mirrors: BTreeMap<String, String>,
}

impl MappingUpdates {
    pub fn new(store: Arc<MappingStore>) -> Self {
        Self {
            store,
            mirrors: BTreeMap::new(),
        }
    }

    pub(crate) fn with_mirrors(mut self, mirrors: BTreeMap<String, String>) -> Self {
        self.mirrors = mirrors;
        self
    }

    pub async fn poll_due(
        &self,
        now: OffsetDateTime,
        shutdown: Option<&watch::Receiver<bool>>,
    ) -> Result<(), ApplicationError> {
        let ids = sqlx::query_scalar::<_, String>(
            r#"
SELECT id
FROM mapping_sources
WHERE
    enabled AND kind = 'git' AND next_check_at <= $1
    AND (
        check_started_at IS NULL
        OR check_started_at <= NOW() - INTERVAL '15 minutes'
    )
ORDER BY next_check_at, id
LIMIT 32
"#,
        )
        .bind(now)
        .fetch_all(&self.store.pool)
        .await
        .map_err(database_error)?;
        let mut checks = futures_util::stream::iter(
            ids.into_iter()
                .map(|id| async move { self.check_due(&id, now, shutdown.cloned()).await }),
        )
        .buffer_unordered(4);
        let mut first_failure = Ok(());
        while let Some(result) = checks.next().await {
            if first_failure.is_ok() {
                first_failure = result;
            }
        }
        first_failure
    }

    async fn check_due(
        &self,
        id: &str,
        now: OffsetDateTime,
        shutdown: Option<watch::Receiver<bool>>,
    ) -> Result<(), ApplicationError> {
        if shutdown
            .as_ref()
            .is_some_and(|signal| *signal.borrow() || signal.has_changed().is_err())
        {
            return Ok(());
        }
        let source = sqlx::query_as::<_, DueSource>(
            r#"
UPDATE mapping_sources
SET generation = generation + 1, check_started_at = NOW()
WHERE
    id = $1 AND enabled AND kind = 'git' AND next_check_at <= $2
    AND (
        check_started_at IS NULL
        OR check_started_at <= NOW() - INTERVAL '15 minutes'
    )
RETURNING
    id,
    generation,
    url,
    branch,
    check_interval_minutes,
    revision,
    consecutive_failures
"#,
        )
        .bind(id)
        .bind(now)
        .fetch_optional(&self.store.pool)
        .await
        .map_err(database_error)?;
        let Some(source) = source else {
            return Ok(());
        };
        if let Some(mut shutdown) = shutdown {
            tokio::select! {
                biased;
                _ = shutdown.wait_for(|stopped| *stopped) => {}
                result = self.check(&source, now) => return result,
            }
            self.release_claim(&source).await
        } else {
            self.check(&source, now).await
        }
    }

    async fn release_claim(&self, source: &DueSource) -> Result<(), ApplicationError> {
        sqlx::query(
            r#"
UPDATE mapping_sources SET check_started_at = NULL
WHERE id = $1 AND generation = $2
"#,
        )
        .bind(&source.id)
        .bind(source.generation)
        .execute(&self.store.pool)
        .await
        .map_err(database_error)?;
        Ok(())
    }

    async fn check(&self, source: &DueSource, now: OffsetDateTime) -> Result<(), ApplicationError> {
        let fetched = self
            .store
            .git
            .fetch(
                &source.id,
                self.mirrors.get(&source.url).unwrap_or(&source.url),
                &source.branch,
                source.revision.as_deref(),
            )
            .await;
        let failure = match fetched {
            Ok(None) => None,
            Ok(Some(update)) => match self.store.install(source, update, now).await {
                Ok(()) => return Ok(()),
                Err(error) => Some(error),
            },
            Err(error) => Some(error),
        };
        self.store.finish_check(source, now, failure).await
    }
}

impl MappingStore {
    async fn install(
        &self,
        source: &DueSource,
        mut update: Update,
        now: OffsetDateTime,
    ) -> Result<(), ApplicationError> {
        let mut tx = self.pool.begin().await.map_err(database_error)?;
        tokio::select! {
            staged = install::stage(&mut tx, &mut update) => staged?,
            never = self.renew_claim(source) => match never {},
        }
        lock_write(&mut tx).await?;
        if !self.is_current(&mut tx, source).await? {
            return Ok(());
        }
        install::apply(&mut tx, &source.id, &update).await?;
        record_check(&mut tx, source, now, None).await?;
        self.commit_write(tx).await?;
        tracing::info!(
            source = %source.id,
            revision = %update.revision,
            complete = update.complete,
            "mapping Git revision applied"
        );
        Ok(())
    }

    async fn finish_check(
        &self,
        source: &DueSource,
        now: OffsetDateTime,
        failure: Option<ApplicationError>,
    ) -> Result<(), ApplicationError> {
        let mut tx = self.begin_write(None).await?;
        if !self.is_current(&mut tx, source).await? {
            return Ok(());
        }
        if let Some(error) = &failure {
            tracing::warn!(
                source = %source.id,
                %error,
                "mapping Git update failed; retaining last valid mappings"
            );
        }
        record_check(&mut tx, source, now, failure.map(|error| error.message)).await?;
        tx.commit().await.map_err(database_error)
    }

    async fn renew_claim(&self, source: &DueSource) -> Infallible {
        let mut renewal = tokio::time::interval(CLAIM_RENEWAL);
        renewal.tick().await;
        loop {
            renewal.tick().await;
            let renewed = sqlx::query(
                r#"
UPDATE mapping_sources SET check_started_at = now()
WHERE id = $1 AND generation = $2
"#,
            )
            .bind(&source.id)
            .bind(source.generation)
            .execute(&self.pool)
            .await;
            if let Err(error) = renewed {
                tracing::warn!(source.id = %source.id, %error, "mapping check claim renewal failed");
            }
        }
    }

    async fn is_current(
        &self,
        connection: &mut PgConnection,
        source: &DueSource,
    ) -> Result<bool, ApplicationError> {
        let current: Option<bool> = sqlx::query_scalar(
            r#"
SELECT generation = $2 AND enabled
FROM mapping_sources
WHERE id = $1
FOR UPDATE
"#,
        )
        .bind(&source.id)
        .bind(source.generation)
        .fetch_optional(connection)
        .await
        .map_err(database_error)?;
        if current.is_none() {
            self.git.discard(&source.id).await;
        }
        Ok(current == Some(true))
    }
}

async fn record_check(
    connection: &mut PgConnection,
    source: &DueSource,
    now: OffsetDateTime,
    error: Option<String>,
) -> Result<(), ApplicationError> {
    let failures = match error {
        Some(_) => source.consecutive_failures.saturating_add(1),
        None => 0,
    };
    let error = error.map(|error| error.chars().take(2048).collect::<String>());
    sqlx::query(
        r#"
UPDATE mapping_sources SET
    last_checked_at = $2,
    next_check_at = $3,
    consecutive_failures = $4,
    last_error = $5,
    check_started_at = NULL,
    last_successful_check_at
    = CASE WHEN $5 IS NULL THEN $2 ELSE last_successful_check_at END
WHERE id = $1
"#,
    )
    .bind(&source.id)
    .bind(now)
    .bind(
        source
            .check_interval_minutes
            .map(|minutes| now + retry_delay(minutes, failures)),
    )
    .bind(failures)
    .bind(error)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

fn retry_delay(interval_minutes: i32, failures: i32) -> time::Duration {
    let retries = (failures - 1).max(0) as u32;
    let minutes = interval_minutes.saturating_mul(2_i32.saturating_pow(retries));
    time::Duration::minutes(i64::from(minutes)).min(time::Duration::weeks(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_back_off_without_overflow() {
        assert_eq!(retry_delay(1, 0), time::Duration::minutes(1));
        assert_eq!(retry_delay(1, 1), time::Duration::minutes(1));
        assert_eq!(retry_delay(1, 2), time::Duration::minutes(2));
        assert_eq!(retry_delay(1, i32::MAX), time::Duration::weeks(1));
    }
}
