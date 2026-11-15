use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{Error, ReviewImpact, Run, RunDetail, RunStatus, SyncStore, WriteDetail};
use crate::models::sync::ContentEvidence;

const RUN_PAGE: usize = 25;
const WRITE_PAGE: usize = 25;

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Runs in your workspace matching the filters, newest first.")]
pub struct RunsPage {
    pub runs: Vec<Run>,
    pub next_cursor: Option<Uuid>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WritesPage {
    pub writes: Vec<WriteDetail>,
    pub next_cursor: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct Details {
    #[sqlx(flatten)]
    run: Run,
    #[sqlx(flatten)]
    impact: ReviewImpact,
    #[sqlx(json(nullable))]
    content_evidence: Option<ContentEvidence>,
}

impl SyncStore {
    pub async fn runs(
        &self,
        user_id: Uuid,
        policy: Option<Uuid>,
        status: Option<RunStatus>,
        cursor: Option<Uuid>,
    ) -> Result<RunsPage, Error> {
        let mut runs: Vec<Run> = sqlx::query_as(
            r#"
SELECT
    r.id, r.review_token, r.policy_id, r.trigger, r.name, r.status,
    (extract(EPOCH FROM r.created_at) * 1000)::bigint AS created_at,
    (SELECT count(*) FROM sync_writes w WHERE w.run_id = r.id) AS write_count,
    coalesce(
        (SELECT sum(g.count) FROM sync_finding_groups g WHERE g.run_id = r.id),
        0
    )::bigint AS finding_count
FROM sync_runs r
WHERE
    r.user_id = $1
    AND ($2 IS NULL OR r.policy_id = $2)
    AND ($3 IS NULL OR r.status = $3)
    AND ($4 IS NULL OR (r.created_at, r.id) < (
        SELECT anchor.created_at, anchor.id
        FROM sync_runs anchor
        WHERE anchor.id = $4 AND anchor.user_id = $1
    ))
ORDER BY r.created_at DESC, r.id DESC
LIMIT $5
"#,
        )
        .bind(user_id)
        .bind(policy)
        .bind(status)
        .bind(cursor)
        .bind((RUN_PAGE + 1) as i64)
        .fetch_all(&self.0)
        .await?;
        let more = runs.len() > RUN_PAGE;
        runs.truncate(RUN_PAGE);
        let next_cursor = more.then(|| runs.last().expect("nonempty page").id);
        Ok(RunsPage { runs, next_cursor })
    }

    pub async fn run(&self, user_id: Uuid, id: Uuid) -> Result<RunDetail, Error> {
        let details: Details = sqlx::query_as(
            r#"
SELECT
    r.id, r.review_token, r.policy_id, r.trigger, r.name, r.status,
    (extract(EPOCH FROM r.created_at) * 1000)::bigint AS created_at,
    counts.*,
    coalesce(
        (SELECT sum(g.count) FROM sync_finding_groups g WHERE g.run_id = r.id),
        0
    )::bigint AS finding_count,
    r.content_evidence
FROM sync_runs r
CROSS JOIN
    LATERAL (
        SELECT
            count(*) AS write_count,
            count(*) FILTER (WHERE reviewing) AS pending,
            count(*) FILTER (WHERE reviewing AND 'entry' = any(impact))
                AS entries,
            count(*) FILTER (
                WHERE reviewing AND 'entry_removal' = any(impact)
            ) AS entry_removals,
            count(*) FILTER (WHERE reviewing AND 'history' = any(impact))
                AS history,
            count(*) FILTER (
                WHERE reviewing AND 'indirect_history' = any(impact)
            ) AS indirect_history,
            count(*) FILTER (WHERE reviewing AND 'clear' = any(impact))
                AS clearances,
            count(*) FILTER (WHERE reviewing AND 'rating' = any(impact))
                AS rating_changes,
            count(*) FILTER (WHERE reviewing AND 'status' = any(impact))
                AS status_changes,
            count(*) FILTER (WHERE reviewing AND 'completions' = any(impact))
                AS completion_changes,
            count(*) FILTER (WHERE reviewing AND 'remove' = any(impact))
                AS list_removals,
            count(*) FILTER (WHERE reviewing AND 'note' = any(impact))
                AS note_changes
        FROM (
            SELECT impact, status = 'review' AS reviewing
            FROM sync_writes
            WHERE run_id = r.id
        ) w
    ) counts
WHERE r.user_id = $1 AND r.id = $2
"#,
        )
        .bind(user_id)
        .bind(id)
        .fetch_optional(&self.0)
        .await?
        .ok_or(Error::Changed)?;
        let page = self.run_writes(user_id, id, None).await?;
        let (coverage, mapping_revision, request) = details
            .content_evidence
            .map(|evidence| {
                (
                    evidence.coverage,
                    (!evidence.mapping_revision.is_empty()).then_some(evidence.mapping_revision),
                    evidence.request,
                )
            })
            .unwrap_or_default();
        Ok(RunDetail {
            impact: details.impact,
            coverage,
            mapping_revision,
            request,
            run: details.run,
            writes: page.writes,
            next_write_cursor: page.next_cursor,
        })
    }

    pub async fn run_writes(
        &self,
        user_id: Uuid,
        run: Uuid,
        cursor: Option<Uuid>,
    ) -> Result<WritesPage, Error> {
        let mut rows: Vec<WriteDetail> = sqlx::query_as(
            r#"
SELECT
    w.id, w.document, w.status, w.error, w.attempts, w.outcome, w.resolution,
    w.effect_receipts
FROM sync_writes w
JOIN sync_runs r ON w.run_id = r.id
WHERE r.user_id = $1 AND r.id = $2 AND ($3 IS NULL OR w.id > $3)
ORDER BY w.id
LIMIT $4
"#,
        )
        .bind(user_id)
        .bind(run)
        .bind(cursor)
        .bind((WRITE_PAGE + 1) as i64)
        .fetch_all(&self.0)
        .await?;
        let more = rows.len() > WRITE_PAGE;
        rows.truncate(WRITE_PAGE);
        let next_cursor = more.then(|| rows.last().expect("nonempty page").id);
        Ok(WritesPage {
            writes: rows,
            next_cursor,
        })
    }
}

pub(super) async fn record_activity(
    tx: &mut PgConnection,
    run: Uuid,
    summary: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
INSERT INTO activity (user_id, kind, status, run_id, title, summary)
SELECT user_id, 'run' AS kind, status, id, name, $2 AS summary
FROM sync_runs
WHERE id = $1
"#,
    )
    .bind(run)
    .bind(summary)
    .execute(tx)
    .await?;
    Ok(())
}
