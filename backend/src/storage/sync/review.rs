use sqlx::PgConnection;
use uuid::Uuid;

use super::{Error, RunDetail, RunStatus, SyncStore, WriteStatus};
use crate::models::sync::ReviewDecision;

impl SyncStore {
    pub async fn review(
        &self,
        run: Uuid,
        token: Uuid,
        writes: Option<&[Uuid]>,
        decision: ReviewDecision,
    ) -> Result<RunDetail, Error> {
        let valid_selection = match writes {
            None => matches!(decision, ReviewDecision::Approve),
            Some(ids) => (1..=1000).contains(&ids.len()),
        };
        if !valid_selection {
            return Err(Error::Invalid("Select writes to review.".into()));
        }
        let mut tx = self.0.begin().await?;
        let status: RunStatus = sqlx::query_scalar(
            r#"
SELECT status
FROM sync_runs
WHERE id = $1 AND review_token = $2
FOR UPDATE
"#,
        )
        .bind(run)
        .bind(token)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Changed)?;
        if !matches!(
            status,
            RunStatus::Previewed | RunStatus::AwaitingReview | RunStatus::Applying
        ) {
            return Err(Error::Changed);
        }
        sqlx::query(
            r#"
UPDATE sync_writes
SET status = $3, error = NULL
WHERE
    run_id = $1
    AND status = 'review'
    AND (
        $2::UUID[] IS NULL
        OR id = ANY($2)
    )
"#,
        )
        .bind(run)
        .bind(writes)
        .bind(match decision {
            ReviewDecision::Approve => WriteStatus::Queued,
            ReviewDecision::Skip => WriteStatus::Skipped,
        })
        .execute(&mut *tx)
        .await?;
        settle(&mut tx, run).await?;
        tx.commit().await?;
        self.run(run).await
    }

    pub async fn cancel(&self, run: Uuid) -> Result<(), Error> {
        let mut tx = self.0.begin().await?;
        let changed = sqlx::query(
            r#"
UPDATE sync_runs
SET status = 'cancelled', planning_lease = NULL, planning_until = NULL
WHERE
    id = $1
    AND status IN (
        'queued', 'planning', 'previewed', 'awaiting_review', 'applying'
    )
"#,
        )
        .bind(run)
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() == 0 {
            return Err(Error::Changed);
        }
        sqlx::query(
            r#"
UPDATE sync_writes
SET status = 'cancelled'
WHERE
    run_id = $1
    AND status IN ('review', 'queued')
"#,
        )
        .bind(run)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

pub(super) async fn settle(tx: &mut PgConnection, run: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
UPDATE sync_runs
SET
    status = CASE
        WHEN
            EXISTS
            (
                SELECT 1
                FROM sync_writes
                WHERE
                    run_id = $1
                    AND status IN ('queued', 'dispatching')
            ) THEN 'applying'
        WHEN
            EXISTS
            (
                SELECT 1
                FROM sync_writes
                WHERE
                    run_id = $1
                    AND status = 'review'
            ) THEN 'awaiting_review'
        WHEN
            EXISTS
            (
                SELECT 1
                FROM sync_writes
                WHERE
                    run_id = $1
                    AND status IN ('failed', 'blocked')
            ) THEN 'failed'
        ELSE 'completed'
    END
WHERE
    id = $1
    AND status <> 'cancelled'
"#,
    )
    .bind(run)
    .execute(tx)
    .await?;
    Ok(())
}
