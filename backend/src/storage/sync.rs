use std::time::Duration;

use serde::Serialize;
use sqlx::{FromRow, PgPool, types::Json};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::sync::{Change, Plan, Route, Unmatched},
};

const RECENT_RUNS: i64 = 50;

#[derive(Clone)]
pub struct SyncStore(PgPool);

#[derive(Debug, thiserror::Error)]
pub enum SyncStoreError {
    #[error("synchronization storage failed: {0}")]
    Database(#[from] sqlx::Error),
    #[error("synchronization run does not exist")]
    RunNotFound,
    #[error("the policy already has a run that is not finished")]
    RunInProgress,
    #[error("the run is not waiting for a review")]
    NotAwaitingReview,
    #[error("the run has no such change")]
    WriteNotFound,
}

#[derive(Debug, FromRow)]
pub struct Run {
    pub id: Uuid,
    pub policy_id: Uuid,
    pub policy_name: String,
    #[sqlx(flatten)]
    pub route: Route,
    pub source_name: String,
    pub destination_name: String,
    pub status: RunStatus,
    pub changes: i64,
    pub applied: i64,
    pub failed: i64,
    pub created_at: OffsetDateTime,
    pub finished_at: Option<OffsetDateTime>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Planning,
    AwaitingReview,
    Applying,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, FromRow)]
pub struct QueuedRun {
    pub id: Uuid,
    #[sqlx(flatten)]
    pub route: Route,
    pub attempts: i32,
}

#[derive(Debug, FromRow)]
pub struct Write {
    pub id: Uuid,
    pub run_id: Uuid,
    #[sqlx(json, rename = "document")]
    pub change: Change,
    pub status: WriteStatus,
    pub attempts: i32,
    pub next_attempt_at: OffsetDateTime,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum WriteStatus {
    Review,
    Queued,
    Writing,
    Applied,
    Unchanged,
    Skipped,
    Failed,
    Cancelled,
}

impl From<SyncStoreError> for ApplicationError {
    fn from(error: SyncStoreError) -> Self {
        let code = match error {
            SyncStoreError::Database(error) => {
                tracing::error!(%error, "synchronization storage failed");
                return Self::internal("synchronization storage failed");
            }
            SyncStoreError::RunNotFound => ApplicationErrorCode::RunNotFound,
            SyncStoreError::RunInProgress => ApplicationErrorCode::RunInProgress,
            SyncStoreError::NotAwaitingReview => ApplicationErrorCode::RunNotAwaitingReview,
            SyncStoreError::WriteNotFound => ApplicationErrorCode::WriteNotFound,
        };
        Self::new(code, error.to_string())
    }
}

impl SyncStore {
    pub fn new(pool: PgPool) -> Self {
        Self(pool)
    }

    pub async fn create(&self, policy: Uuid) -> Result<Run, SyncStoreError> {
        let id: Option<Uuid> = sqlx::query_scalar(
            r#"
INSERT INTO sync_runs (policy_id, source_id, destination_id, status)
SELECT
    id AS policy_id,
    source_id,
    destination_id,
    'queued' AS status
FROM sync_policies
WHERE id = $1
ON CONFLICT (policy_id) WHERE finished_at IS NULL DO NOTHING
RETURNING id
"#,
        )
        .bind(policy)
        .fetch_optional(&self.0)
        .await?;
        self.run(id.ok_or(SyncStoreError::RunInProgress)?).await
    }

    pub async fn run(&self, id: Uuid) -> Result<Run, SyncStoreError> {
        let mut runs = self.select(Some(id)).await?;
        runs.pop().ok_or(SyncStoreError::RunNotFound)
    }

    pub async fn recent(&self) -> Result<Vec<Run>, SyncStoreError> {
        self.select(None).await
    }

    pub async fn writes(&self, run: Uuid) -> Result<Vec<Write>, SyncStoreError> {
        self.run(run).await?;
        Ok(sqlx::query_as(
            r#"
SELECT id, run_id, document, status, attempts, next_attempt_at, error
FROM sync_writes
WHERE run_id = $1
ORDER BY position
"#,
        )
        .bind(run)
        .fetch_all(&self.0)
        .await?)
    }

    pub async fn unmatched(&self, run: Uuid) -> Result<Vec<Unmatched>, SyncStoreError> {
        self.run(run).await?;
        Ok(sqlx::query_as(
            r#"
SELECT item_key, title, count
FROM sync_unmatched
WHERE run_id = $1
ORDER BY position
"#,
        )
        .bind(run)
        .fetch_all(&self.0)
        .await?)
    }

    pub async fn apply(&self, run: Uuid) -> Result<Run, SyncStoreError> {
        self.run(run).await?;
        let mut transaction = self.0.begin().await?;
        let updated = sqlx::query(
            r#"
UPDATE sync_runs
SET status = 'applying'
WHERE id = $1 AND status = 'awaiting_review'
"#,
        )
        .bind(run)
        .execute(&mut *transaction)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(SyncStoreError::NotAwaitingReview);
        }
        sqlx::query(
            r#"
UPDATE sync_writes
SET status = 'queued'
WHERE run_id = $1 AND status = 'review'
"#,
        )
        .bind(run)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        self.run(run).await
    }

    pub async fn include(
        &self,
        run: Uuid,
        write: Uuid,
        include: bool,
    ) -> Result<Write, SyncStoreError> {
        if self.run(run).await?.status != RunStatus::AwaitingReview {
            return Err(SyncStoreError::NotAwaitingReview);
        }
        let status = if include {
            WriteStatus::Review
        } else {
            WriteStatus::Skipped
        };
        sqlx::query_as(
            r#"
UPDATE sync_writes
SET status = $3
WHERE id = $2 AND run_id = $1 AND status IN ('review', 'skipped')
RETURNING id, run_id, document, status, attempts, next_attempt_at, error
"#,
        )
        .bind(run)
        .bind(write)
        .bind(status)
        .fetch_optional(&self.0)
        .await?
        .ok_or(SyncStoreError::WriteNotFound)
    }

    // A write that has already been sent is allowed to finish.
    pub async fn cancel(&self, run: Uuid) -> Result<Run, SyncStoreError> {
        self.run(run).await?;
        let mut transaction = self.0.begin().await?;
        sqlx::query(
            r#"
UPDATE sync_runs
SET status = 'cancelled', finished_at = current_timestamp
WHERE id = $1 AND finished_at IS NULL
"#,
        )
        .bind(run)
        .execute(&mut *transaction)
        .await?;
        sqlx::query(
            r#"
UPDATE sync_writes
SET status = 'cancelled'
WHERE run_id = $1 AND status IN ('review', 'queued')
"#,
        )
        .bind(run)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        self.run(run).await
    }

    pub async fn claim_run(&self) -> Result<Option<QueuedRun>, SyncStoreError> {
        Ok(sqlx::query_as(
            r#"
UPDATE sync_runs
SET status = 'planning', attempts = attempts + 1
WHERE
    id = (
        SELECT id
        FROM sync_runs
        WHERE status = 'queued' AND next_attempt_at <= current_timestamp
        ORDER BY created_at
        LIMIT 1
        FOR UPDATE SKIP LOCKED
    )
RETURNING id, source_id, destination_id, attempts
"#,
        )
        .fetch_optional(&self.0)
        .await?)
    }

    pub async fn record_plan(&self, run: Uuid, plan: &Plan) -> Result<(), SyncStoreError> {
        let mut transaction = self.0.begin().await?;
        let status: Option<RunStatus> = sqlx::query_scalar(
            r#"
UPDATE sync_runs run
SET
    status = CASE
        WHEN $2 THEN 'completed'
        WHEN policy.requires_review THEN 'awaiting_review'
        ELSE 'applying'
    END,
    finished_at = CASE WHEN $2 THEN current_timestamp END
FROM sync_policies policy
WHERE run.id = $1 AND run.status = 'planning' AND policy.id = run.policy_id
RETURNING run.status
"#,
        )
        .bind(run)
        .bind(plan.changes.is_empty())
        .fetch_optional(&mut *transaction)
        .await?;
        let write_status = match status {
            None => return Ok(()),
            Some(RunStatus::Applying) => WriteStatus::Queued,
            Some(_) => WriteStatus::Review,
        };
        sqlx::query(
            r#"
INSERT INTO sync_writes (run_id, position, document, status)
SELECT $1 AS run_id, change.position, change.document, $3 AS status
FROM jsonb_array_elements($2) WITH ORDINALITY AS change (document, position)
"#,
        )
        .bind(run)
        .bind(Json(&plan.changes))
        .bind(write_status)
        .execute(&mut *transaction)
        .await?;
        sqlx::query(
            r#"
INSERT INTO sync_unmatched (run_id, position, item_key, title, count)
SELECT
    $1 AS run_id,
    item.position,
    item.document ->> 'key' AS item_key,
    item.document ->> 'title' AS title,
    (item.document ->> 'count')::BIGINT
FROM jsonb_array_elements($2) WITH ORDINALITY AS item (document, position)
"#,
        )
        .bind(run)
        .bind(Json(&plan.unmatched))
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn postpone_run(&self, run: Uuid, delay: Duration) -> Result<(), SyncStoreError> {
        sqlx::query(
            r#"
UPDATE sync_runs
SET
    status = 'queued',
    next_attempt_at = current_timestamp + make_interval(secs => $2)
WHERE id = $1 AND status = 'planning'
"#,
        )
        .bind(run)
        .bind(delay.as_secs_f64())
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn fail_run(&self, run: Uuid, error: &str) -> Result<(), SyncStoreError> {
        sqlx::query(
            r#"
UPDATE sync_runs
SET status = 'failed', error = $2, finished_at = current_timestamp
WHERE id = $1 AND status = 'planning'
"#,
        )
        .bind(run)
        .bind(error)
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn claim_write(&self) -> Result<Option<Write>, SyncStoreError> {
        Ok(sqlx::query_as(
            r#"
UPDATE sync_writes
SET status = 'writing', attempts = attempts + 1
WHERE
    id = (
        SELECT waiting.id
        FROM sync_writes waiting
        INNER JOIN sync_runs run ON run.id = waiting.run_id
        WHERE
            waiting.status = 'queued'
            AND waiting.next_attempt_at <= current_timestamp
        ORDER BY run.created_at, waiting.position
        LIMIT 1
        FOR UPDATE OF waiting SKIP LOCKED
    )
RETURNING id, run_id, document, status, attempts, next_attempt_at, error
"#,
        )
        .fetch_optional(&self.0)
        .await?)
    }

    pub async fn finish_write(
        &self,
        write: &Write,
        status: WriteStatus,
        error: Option<&str>,
    ) -> Result<(), SyncStoreError> {
        let mut transaction = self.0.begin().await?;
        sqlx::query("UPDATE sync_writes SET status = $2, error = $3 WHERE id = $1")
            .bind(write.id)
            .bind(status)
            .bind(error)
            .execute(&mut *transaction)
            .await?;
        sqlx::query(
            r#"
UPDATE sync_runs
SET status = 'completed', finished_at = current_timestamp
WHERE
    id = $1
    AND status = 'applying'
    AND NOT EXISTS (
        SELECT 1
        FROM sync_writes
        WHERE run_id = $1 AND status IN ('queued', 'writing')
    )
"#,
        )
        .bind(write.run_id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    // The service that refused this write would refuse the others in the run too.
    pub async fn postpone_writes(
        &self,
        write: &Write,
        delay: Duration,
        error: &str,
    ) -> Result<(), SyncStoreError> {
        sqlx::query(
            r#"
UPDATE sync_writes
SET
    status = 'queued',
    next_attempt_at = current_timestamp + make_interval(secs => $3),
    error = CASE WHEN id = $1 THEN $4 ELSE error END
WHERE id = $1 OR (run_id = $2 AND status = 'queued')
"#,
        )
        .bind(write.id)
        .bind(write.run_id)
        .bind(delay.as_secs_f64())
        .bind(error)
        .execute(&self.0)
        .await?;
        Ok(())
    }

    // An interrupted write can be sent again. If it arrived, the item no longer has the expected revision.
    pub async fn recover(&self) -> Result<(), SyncStoreError> {
        for query in [
            "UPDATE sync_runs SET status = 'queued' WHERE status = 'planning'",
            "UPDATE sync_writes SET status = 'queued' WHERE status = 'writing'",
        ] {
            sqlx::query(query).execute(&self.0).await?;
        }
        Ok(())
    }

    async fn select(&self, id: Option<Uuid>) -> Result<Vec<Run>, SyncStoreError> {
        Ok(sqlx::query_as(
            r#"
SELECT
    run.id,
    run.policy_id,
    policy.display_name AS policy_name,
    run.source_id,
    run.destination_id,
    run.status,
    run.created_at,
    run.finished_at,
    run.error,
    source_connection.display_name
    || ' · ' || source.display_name AS source_name,
    destination_connection.display_name
    || ' · ' || destination.display_name AS destination_name,
    count(*) FILTER (WHERE sync_write.status <> 'skipped') AS changes,
    count(*) FILTER (WHERE sync_write.status = 'applied') AS applied,
    count(*) FILTER (WHERE sync_write.status = 'failed') AS failed
FROM sync_runs run
INNER JOIN sync_policies policy ON policy.id = run.policy_id
INNER JOIN sources source ON source.id = run.source_id
INNER JOIN connections source_connection
    ON source_connection.id = source.connection_id
INNER JOIN sources destination ON destination.id = run.destination_id
INNER JOIN connections destination_connection
    ON destination_connection.id = destination.connection_id
LEFT JOIN sync_writes sync_write ON sync_write.run_id = run.id
WHERE $1::uuid IS NULL OR run.id = $1
GROUP BY
    run.id,
    policy.id,
    source.id,
    source_connection.id,
    destination.id,
    destination_connection.id
ORDER BY run.created_at DESC
LIMIT $2
"#,
        )
        .bind(id)
        .bind(RECENT_RUNS)
        .fetch_all(&self.0)
        .await?)
    }
}
