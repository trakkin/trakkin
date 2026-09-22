use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{Error, Run, RunDetail, RunStatus, SyncStore, WriteDetail};
use crate::models::sync::Unmatched;

const RUN_PAGE: usize = 25;
const WRITE_PAGE: usize = 25;

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Runs matching the filters, newest first.")]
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

impl SyncStore {
    pub async fn runs(
        &self,
        policy: Option<Uuid>,
        status: Option<RunStatus>,
        cursor: Option<Uuid>,
    ) -> Result<RunsPage, Error> {
        let mut runs: Vec<Run> = sqlx::query_as(
            r#"
SELECT
    r.id, r.review_token, r.policy_id, r.trigger, r.name, r.status,
    (extract(EPOCH FROM r.created_at) * 1000)::bigint AS created_at,
    r.error,
    (SELECT count(*) FROM sync_writes w WHERE w.run_id = r.id) AS write_count
FROM sync_runs r
WHERE
    ($1 IS NULL OR r.policy_id = $1)
    AND ($2 IS NULL OR r.status = $2)
    AND ($3 IS NULL OR (r.created_at, r.id) < (
        SELECT anchor.created_at, anchor.id
        FROM sync_runs anchor
        WHERE anchor.id = $3
    ))
ORDER BY r.created_at DESC, r.id DESC
LIMIT $4
"#,
        )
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

    pub async fn run(&self, id: Uuid) -> Result<RunDetail, Error> {
        let run: Run = sqlx::query_as(
            r#"
SELECT
    r.id, r.review_token, r.policy_id, r.trigger, r.name, r.status,
    (extract(EPOCH FROM r.created_at) * 1000)::bigint AS created_at,
    r.error,
    (SELECT count(*) FROM sync_writes w WHERE w.run_id = r.id) AS write_count
FROM sync_runs r
WHERE r.id = $1
"#,
        )
        .bind(id)
        .fetch_optional(&self.0)
        .await?
        .ok_or(Error::Changed)?;
        let page = self.run_writes(id, None).await?;
        Ok(RunDetail {
            run,
            writes: page.writes,
            next_write_cursor: page.next_cursor,
        })
    }

    pub async fn run_writes(&self, run: Uuid, cursor: Option<Uuid>) -> Result<WritesPage, Error> {
        let mut rows: Vec<WriteDetail> = sqlx::query_as(
            r#"
SELECT id, document, status, outcome, error, attempts
FROM sync_writes
WHERE run_id = $1 AND ($2 IS NULL OR id > $2)
ORDER BY id
LIMIT $3
"#,
        )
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

    pub async fn unmatched(&self, run: Uuid) -> Result<Vec<Unmatched>, Error> {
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
}
