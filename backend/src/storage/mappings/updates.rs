use std::{convert::Infallible, sync::Arc, time::Duration};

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

pub struct MappingUpdates {
    store: Arc<MappingStore>,
}

impl MappingUpdates {
    pub fn new(store: Arc<MappingStore>) -> Self {
        Self { store }
    }

    pub async fn poll_due(&self, now: OffsetDateTime) -> Result<(), ApplicationError> {
        self.poll(now, None).await
    }

    async fn poll(
        &self,
        now: OffsetDateTime,
        shutdown: Option<&watch::Receiver<bool>>,
    ) -> Result<(), ApplicationError> {
        let ids = sqlx::query_scalar::<_, String>(
            "SELECT id
FROM mapping_sources
WHERE
    enabled AND kind = 'git' AND next_check_at <= $1
    AND (
        check_started_at IS NULL
        OR check_started_at <= NOW() - INTERVAL '15 minutes'
    )
ORDER BY next_check_at, id
LIMIT 32
",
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
            "UPDATE mapping_sources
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
",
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
                _ = async { let _ = shutdown.wait_for(|stopped| *stopped).await; } => {
                    sqlx::query(
                        "UPDATE mapping_sources SET check_started_at = NULL
WHERE id = $1 AND generation = $2
",
                    )
                    .bind(&source.id)
                    .bind(source.generation)
                    .execute(&self.store.pool)
                    .await
                    .map_err(database_error)?;
                    Ok(())
                }
                result = self.check(&source, now) => result,
            }
        } else {
            self.check(&source, now).await
        }
    }

    async fn check(&self, source: &DueSource, now: OffsetDateTime) -> Result<(), ApplicationError> {
        let fetched = self
            .store
            .git
            .fetch(
                &source.id,
                &source.url,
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

    pub async fn run(self, mut shutdown: watch::Receiver<bool>) {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while !*shutdown.borrow() {
            tokio::select! {
                result = shutdown.changed() => { if result.is_err() || *shutdown.borrow() { return; } }
                _ = interval.tick() => {
                    if let Err(error) = self.poll(OffsetDateTime::now_utc(), Some(&shutdown)).await {
                        tracing::warn!(error = %error, "mapping update scheduling failed");
                    }
                }
            }
        }
    }
}

impl MappingStore {
    async fn install(
        &self,
        source: &DueSource,
        mut update: Update,
        now: OffsetDateTime,
    ) -> Result<(), ApplicationError> {
        let mut transaction = self.pool.begin().await.map_err(database_error)?;
        tokio::select! {
            staged = install::stage(&mut transaction, &mut update) => staged?,
            never = self.renew_claim(source) => match never {},
        }
        lock_write(&mut transaction).await?;
        if !self.is_current(&mut transaction, source).await? {
            return Ok(());
        }
        install::apply(&mut transaction, &source.id, &update).await?;
        record_check(&mut transaction, source, now, None).await?;
        self.commit_write(transaction).await?;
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
        let mut transaction = self.begin_write(None).await?;
        if !self.is_current(&mut transaction, source).await? {
            return Ok(());
        }
        if let Some(error) = &failure {
            tracing::warn!(
                source = %source.id,
                %error,
                "mapping Git update failed; retaining last valid mappings"
            );
        }
        record_check(
            &mut transaction,
            source,
            now,
            failure.map(|error| error.message),
        )
        .await?;
        transaction.commit().await.map_err(database_error)
    }

    async fn renew_claim(&self, source: &DueSource) -> Infallible {
        let mut renewal = tokio::time::interval(CLAIM_RENEWAL);
        renewal.tick().await;
        loop {
            renewal.tick().await;
            let renewed = sqlx::query(
                "UPDATE mapping_sources SET check_started_at = now()
WHERE id = $1 AND generation = $2
",
            )
            .bind(&source.id)
            .bind(source.generation)
            .execute(&self.pool)
            .await;
            if let Err(error) = renewed {
                tracing::warn!(source = %source.id, %error, "mapping check claim renewal failed");
            }
        }
    }

    async fn is_current(
        &self,
        connection: &mut PgConnection,
        source: &DueSource,
    ) -> Result<bool, ApplicationError> {
        let current: Option<bool> = sqlx::query_scalar(
            "SELECT generation = $2 AND enabled
FROM mapping_sources
WHERE id = $1
FOR UPDATE
",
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
        "UPDATE mapping_sources SET
    last_checked_at = $2,
    next_check_at = $3,
    consecutive_failures = $4,
    last_error = $5,
    check_started_at = NULL,
    last_successful_check_at
    = CASE WHEN $5 IS NULL THEN $2 ELSE last_successful_check_at END
WHERE id = $1
",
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
