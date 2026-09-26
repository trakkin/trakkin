use serde::Serialize;
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{Error, RunDetail, RunStatus, SyncStore, WriteStatus};
use crate::{
    models::sync::{Policy, ProposedWrite, Unmatched},
    services::sync::Plan,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[schema(description = "Why Trakkin queued the run.")]
pub enum RunTrigger {
    Manual,
    Schedule,
}

#[derive(FromRow)]
pub struct PlanningRun {
    pub id: Uuid,
    pub policy_id: Option<Uuid>,
    pub policy_revision: i64,
    lease: Uuid,
}

#[derive(Serialize)]
struct WriteEntry<'a> {
    destination: Uuid,
    item_key: &'a str,
    title: &'a str,
    document: &'a ProposedWrite,
}

impl SyncStore {
    pub async fn queue_run(&self, policy_id: Uuid) -> Result<RunDetail, Error> {
        let mut tx = self.0.begin().await?;
        let policy = sqlx::query_as(
            r#"
SELECT id, revision, name, enabled, review, schedule, request
FROM sync_policies
WHERE id = $1
FOR UPDATE
"#,
        )
        .bind(policy_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Changed)?;
        let run = enqueue(&mut tx, &policy, RunTrigger::Manual).await?;
        tx.commit().await?;
        self.run(run).await
    }

    pub async fn queue_due(&self) -> Result<bool, Error> {
        let mut tx = self.0.begin().await?;
        let now = OffsetDateTime::now_utc();
        let due: Option<Policy> = sqlx::query_as(
            r#"
SELECT
    p.id, p.revision, p.name, p.enabled, p.review,
    p.schedule, p.request, p.next_run_at
FROM sync_policies p
WHERE
    p.enabled AND p.next_run_at <= $1
    AND NOT EXISTS (
        SELECT 1
        FROM sync_runs r
        WHERE
            r.policy_id = p.id
            AND r.status IN (
                'queued', 'planning', 'awaiting_review', 'applying'
            )
    )
ORDER BY p.next_run_at, p.id
FOR UPDATE OF p SKIP LOCKED
LIMIT 1
"#,
        )
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(policy) = due else { return Ok(false) };
        let next = policy
            .draft
            .schedule
            .next(now)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        enqueue(&mut tx, &policy, RunTrigger::Schedule).await?;
        sqlx::query("UPDATE sync_policies SET next_run_at = $2 WHERE id = $1")
            .bind(policy.id)
            .bind(next)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn claim_plan(&self) -> Result<Option<PlanningRun>, Error> {
        Ok(sqlx::query_as(
            r#"
WITH next AS (
    SELECT id
    FROM sync_runs
    WHERE
        status = 'queued'
        OR (status = 'planning' AND planning_until <= CURRENT_TIMESTAMP)
    ORDER BY created_at, id
    FOR UPDATE SKIP LOCKED
    LIMIT 1
)

UPDATE sync_runs r
SET
    status = 'planning', planning_lease = GEN_RANDOM_UUID(),
    planning_until = CURRENT_TIMESTAMP + INTERVAL '5 minutes'
FROM next
WHERE r.id = next.id
RETURNING
    r.id,
    r.policy_id,
    COALESCE(r.policy_revision, 0) AS policy_revision,
    r.planning_lease AS lease
"#,
        )
        .fetch_optional(&self.0)
        .await?)
    }

    pub async fn finish_plan(
        &self,
        run: &PlanningRun,
        plan: Result<Plan, String>,
    ) -> Result<(), Error> {
        let mut tx = self.0.begin().await?;
        let policy: Option<(i64, bool)> =
            sqlx::query_as("SELECT revision, review FROM sync_policies WHERE id = $1 FOR SHARE")
                .bind(run.policy_id)
                .fetch_optional(&mut *tx)
                .await?;
        let claimed: Option<Uuid> = sqlx::query_scalar(
            r#"
SELECT id
FROM sync_runs
WHERE
    id = $1 AND status = 'planning' AND planning_lease = $2
    AND planning_until > CURRENT_TIMESTAMP
FOR UPDATE
"#,
        )
        .bind(run.id)
        .bind(run.lease)
        .fetch_optional(&mut *tx)
        .await?;
        if claimed.is_none() {
            return Ok(());
        }
        let review = policy
            .filter(|(revision, _)| *revision == run.policy_revision)
            .map(|(_, review)| review)
            .ok_or("The policy changed before planning finished".to_owned());
        let (status, plan, error) = match review.and_then(|review| Ok((review, plan?))) {
            Ok((review, plan)) => {
                let status = if plan.writes.is_empty() {
                    RunStatus::Completed
                } else if review {
                    RunStatus::AwaitingReview
                } else {
                    RunStatus::Applying
                };
                (status, plan, None)
            }
            Err(message) => (RunStatus::Failed, Plan::default(), Some(message)),
        };
        insert_writes(&mut tx, run.id, status, &plan.writes).await?;
        insert_unmatched(&mut tx, run.id, &plan.unmatched).await?;
        sqlx::query(
            r#"
UPDATE sync_runs
SET
    status = $2,
    error = $3,
    review_token = GEN_RANDOM_UUID(),
    planning_lease = NULL,
    planning_until = NULL
WHERE id = $1
"#,
        )
        .bind(run.id)
        .bind(status)
        .bind(error)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

async fn enqueue(
    tx: &mut PgConnection,
    policy: &Policy,
    trigger: RunTrigger,
) -> Result<Uuid, Error> {
    let id = crate::random_uuid()?;
    sqlx::query(
        r#"
INSERT INTO sync_runs (
    id, policy_id, policy_revision, name, status, trigger
) VALUES ($1, $2, $3, $4, 'queued', $5)
"#,
    )
    .bind(id)
    .bind(policy.id)
    .bind(policy.revision)
    .bind(&policy.draft.name)
    .bind(trigger)
    .execute(tx)
    .await?;
    Ok(id)
}

async fn insert_writes(
    tx: &mut PgConnection,
    run: Uuid,
    status: RunStatus,
    writes: &[ProposedWrite],
) -> Result<(), Error> {
    let status = if status == RunStatus::Applying {
        WriteStatus::Queued
    } else {
        WriteStatus::Review
    };
    for chunk in writes.chunks(500) {
        let entries: Vec<_> = chunk
            .iter()
            .map(|write| WriteEntry {
                destination: write.destination,
                item_key: &write.item_key,
                title: &write.title,
                document: write,
            })
            .collect();
        sqlx::query(
            r#"
INSERT INTO sync_writes (
    id,
    run_id,
    source_id,
    item_key,
    title,
    document,
    status
)
SELECT
    gen_random_uuid() AS id, $1 AS run_id, entries.destination,
    entries.item_key,
    entries.title,
    entries.document,
    $2 AS status
FROM jsonb_to_recordset($3) AS entries (
    destination uuid,
    item_key text,
    title text,
    document jsonb
)
"#,
        )
        .bind(run)
        .bind(status)
        .bind(Json(entries))
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

async fn insert_unmatched(
    tx: &mut PgConnection,
    run: Uuid,
    unmatched: &[Unmatched],
) -> Result<(), Error> {
    sqlx::query(
        r#"
INSERT INTO sync_unmatched (run_id, position, item_key, title, count)
SELECT
    $1 AS run_id,
    item.position,
    item.document ->> 'key' AS item_key,
    item.document ->> 'title' AS title,
    (item.document ->> 'count')::BIGINT AS count
FROM jsonb_array_elements($2) WITH ORDINALITY AS item (document, position)
"#,
    )
    .bind(run)
    .bind(Json(unmatched))
    .execute(tx)
    .await?;
    Ok(())
}
