use std::time::Duration;

use sqlx::{FromRow, types::Json};
use uuid::Uuid;

use super::{Error, SyncStore, WriteStatus, planning::review_impact, review::settle};
use crate::models::sync::{ProposedWrite, Rules};

#[derive(FromRow)]
pub struct ClaimedWrite {
    pub id: Uuid,
    pub run_id: Uuid,
    pub source_id: Uuid,
    #[sqlx(json)]
    pub document: ProposedWrite,
    #[sqlx(json)]
    pub rules: Rules,
    pub attempts: i32,
}

impl SyncStore {
    // An interrupted write becomes due again. Trakkin reads the item before it sends anything.
    pub async fn claim_write(&self) -> Result<Option<ClaimedWrite>, Error> {
        Ok(sqlx::query_as(
            r#"
WITH next AS (
    SELECT w.id
    FROM sync_writes w
    JOIN sync_runs r ON r.id = w.run_id
    WHERE
        r.status = 'applying'
        AND w.status IN ('queued', 'dispatching')
        AND w.next_attempt_at <= CURRENT_TIMESTAMP
    ORDER BY r.created_at, w.id
    FOR UPDATE OF w SKIP LOCKED
    LIMIT 1
)

UPDATE sync_writes w
SET
    status = 'dispatching',
    attempts = w.attempts + 1,
    next_attempt_at = CURRENT_TIMESTAMP + INTERVAL '5 minutes'
FROM next, sync_runs r
WHERE w.id = next.id AND r.id = w.run_id
RETURNING w.id, w.run_id, w.source_id, w.document, r.rules, w.attempts
"#,
        )
        .fetch_optional(&self.0)
        .await?)
    }

    // The service that refused this write would refuse the others in the run too.
    pub async fn postpone_writes(
        &self,
        write: &ClaimedWrite,
        delay: Duration,
        error: &str,
    ) -> Result<(), Error> {
        sqlx::query(
            r#"
UPDATE sync_writes
SET
    status = 'queued',
    next_attempt_at = CURRENT_TIMESTAMP + MAKE_INTERVAL(secs => $4),
    error = CASE WHEN id = $1 THEN $5 ELSE error END
WHERE
    run_id = $2 AND source_id = $3
    AND (status = 'queued' OR (id = $1 AND status = 'dispatching'))
"#,
        )
        .bind(write.id)
        .bind(write.run_id)
        .bind(write.source_id)
        .bind(delay.as_secs_f64())
        .bind(error)
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn finish_write(
        &self,
        write: &ClaimedWrite,
        status: WriteStatus,
        outcome: Option<&str>,
        error: Option<&str>,
        revised: Option<&ProposedWrite>,
    ) -> Result<(), Error> {
        let mut tx = self.0.begin().await?;
        sqlx::query("SELECT id FROM sync_runs WHERE id = $1 FOR UPDATE")
            .bind(write.run_id)
            .execute(&mut *tx)
            .await?;
        let updated = sqlx::query(
            r#"
UPDATE sync_writes
SET
    status = $2,
    outcome = $3,
    error = $4,
    impact = COALESCE($6, impact),
    title = COALESCE($7, title),
    document = COALESCE($5, document),
    next_attempt_at = CURRENT_TIMESTAMP
WHERE id = $1 AND status = 'dispatching' AND attempts = $8
"#,
        )
        .bind(write.id)
        .bind(status)
        .bind(outcome)
        .bind(error)
        .bind(revised.map(Json))
        .bind(revised.map(review_impact))
        .bind(revised.map(|write| &write.title))
        .bind(write.attempts)
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Ok(());
        }
        if revised.is_some() {
            sqlx::query("UPDATE sync_runs SET review_token = gen_random_uuid() WHERE id = $1")
                .bind(write.run_id)
                .execute(&mut *tx)
                .await?;
        }
        settle(&mut tx, write.run_id).await?;
        tx.commit().await?;
        Ok(())
    }
}
