use sqlx::{PgConnection, types::Json};
use uuid::Uuid;

use super::{
    ClaimedWrite, RunDetail, RunStatus, RunTrigger, SyncError, SyncStore, WriteStatus,
    evidence::{approvable, permitted_writes, supersede},
    locks::{field_key, save_lock},
    runs::record_activity,
};
use crate::models::{
    catalog::{Field, FieldValue, Item, Selection, SourceTarget},
    sync::{AttemptAction, Lock, Operation, ProposedWrite, ReviewDecision, WriteOrigin},
};

impl SyncStore {
    pub async fn review(
        &self,
        user_id: Uuid,
        run: Uuid,
        token: Uuid,
        writes: Option<&[Uuid]>,
        decision: ReviewDecision,
    ) -> Result<RunDetail, SyncError> {
        let confirm_removal = matches!(decision, ReviewDecision::ConfirmRemoval);
        let valid_selection = match writes {
            None => matches!(decision, ReviewDecision::Approve),
            Some(ids) if confirm_removal => ids.len() == 1,
            Some(ids) => (1..=1000).contains(&ids.len()),
        };
        if !valid_selection {
            return Err(SyncError::Invalid(
                "Select writes to review. Confirm each entry removal separately.".into(),
            ));
        }
        let requires_evidence = !matches!(decision, ReviewDecision::Skip);
        let mut tx = self.0.begin().await?;
        let trigger: RunTrigger =
            sqlx::query_scalar("SELECT trigger FROM sync_runs WHERE id = $1 AND user_id = $2")
                .bind(run)
                .bind(user_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(SyncError::Changed)?;
        let approving_recovery = trigger == RunTrigger::Recovery
            && matches!(
                decision,
                ReviewDecision::Approve | ReviewDecision::ConfirmRemoval
            );
        let guard = if approving_recovery {
            "SELECT pg_advisory_xact_lock(34123)"
        } else {
            "SELECT pg_advisory_xact_lock_shared(34123)"
        };
        sqlx::query(guard).execute(&mut *tx).await?;
        let status: RunStatus = sqlx::query_scalar(
            r#"
SELECT status
FROM sync_runs
WHERE
    user_id = $1
    AND id = $2 AND review_token = $3
FOR
UPDATE
"#,
        )
        .bind(user_id)
        .bind(run)
        .bind(token)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(SyncError::Changed)?;
        if !matches!(
            status,
            RunStatus::Previewed | RunStatus::AwaitingReview | RunStatus::Applying
        ) {
            return Err(SyncError::Changed);
        }
        if requires_evidence && !approvable(&mut tx, run).await? {
            supersede(&mut tx, run).await?;
            tx.commit().await?;
            return Err(SyncError::Invalid("The policy or its libraries were set up differently when this was planned. Preview the policy again.".into()));
        }
        if status == RunStatus::Previewed {
            replace_open_run(&mut tx, run).await?;
        }
        let permitted = if requires_evidence {
            permitted_writes(&mut tx, run, writes, WriteStatus::Review).await?
        } else {
            Vec::new()
        };
        if permitted
            .iter()
            .any(|row| (row.document.operation == Operation::Remove) != confirm_removal)
        {
            return Err(SyncError::Invalid(
                "Confirm each entry removal separately from other changes.".into(),
            ));
        }
        if approving_recovery && !permitted.is_empty() {
            super::recovery::guard_approval(&mut tx, run, writes).await?;
        }
        if requires_evidence
            && writes.is_none()
            && !matches!(trigger, RunTrigger::Edit | RunTrigger::Recovery)
        {
            // Approve what still holds. The next run plans the rest again.
            let kept = permitted.iter().map(|row| row.id).collect::<Vec<_>>();
            sqlx::query(
                r#"
UPDATE sync_writes
SET
    status = 'cancelled',
    error
    = 'The destination changed. The next run will check it again.'
WHERE run_id = $1 AND status = 'review' AND id <> ALL($2)
"#,
            )
            .bind(run)
            .bind(kept)
            .execute(&mut *tx)
            .await?;
        }
        let updated = sqlx::query(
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
            ReviewDecision::Approve | ReviewDecision::ConfirmRemoval => WriteStatus::Queued,
            ReviewDecision::Skip | ReviewDecision::SkipAndLock { .. } => WriteStatus::Skipped,
        })
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if requires_evidence
            && (updated != permitted.len() as u64
                || writes.is_some_and(|ids| ids.len() != permitted.len()))
        {
            return Err(SyncError::Invalid(
                "A destination has changed or is locked. Preview the policy again.".into(),
            ));
        }
        if let ReviewDecision::SkipAndLock { mode } = decision {
            for row in permitted {
                let write = row.document;
                for baseline in write.fields {
                    let value = row
                        .item
                        .state
                        .as_ref()
                        .and_then(|state| state.value(&baseline.field))
                        .cloned()
                        .flatten();
                    let lock = Lock {
                        item_key: write.item_key.clone(),
                        mode,
                        value: FieldValue {
                            field: baseline.field.clone(),
                            value,
                            changed_at: None,
                        },
                        baseline: Some(baseline),
                    };
                    save_lock(&mut tx, write.destination, &lock).await?;
                }
            }
        }
        settle(&mut tx, run).await?;
        tx.commit().await?;
        self.run(user_id, run).await
    }

    pub async fn cancel(&self, user_id: Uuid, run: Uuid) -> Result<(), SyncError> {
        let mut tx = self.0.begin().await?;
        sqlx::query(
            r#"
SELECT id FROM sync_runs
WHERE
    user_id = $1
    AND id = $2
    AND status IN (
        'queued', 'planning', 'previewed', 'awaiting_review', 'applying'
    )
FOR UPDATE
"#,
        )
        .bind(user_id)
        .bind(run)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(SyncError::Changed)?;
        cancel(&mut tx, run, None).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn resolve_attempt(
        &self,
        user_id: Uuid,
        run: Uuid,
        write: Uuid,
        attempt: i32,
        action: AttemptAction,
    ) -> Result<RunDetail, SyncError> {
        let mut tx = self.0.begin().await?;
        sqlx::query("SELECT id FROM sync_runs WHERE id = $1 AND user_id = $2 FOR UPDATE")
            .bind(run)
            .bind(user_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(SyncError::Changed)?;
        let updated = sqlx::query(
            r#"
UPDATE sync_writes
SET
    status = CASE WHEN $4 THEN 'reading_back' ELSE status END,
    acknowledged_at
    = CASE WHEN $4 THEN acknowledged_at ELSE current_timestamp END,
    resolution
    = CASE
        WHEN $4 THEN 'Checking the destination without resending' ELSE
            'Unknown outcome acknowledged. No retry authorized.'
    END
WHERE
    run_id = $1 AND id = $2 AND attempts = $3 AND attempts > 0
    AND status = 'uncertain' AND ($4 OR acknowledged_at IS NULL)
"#,
        )
        .bind(run)
        .bind(write)
        .bind(attempt)
        .bind(matches!(action, AttemptAction::CheckAgain))
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() != 1 {
            return Err(SyncError::Changed);
        }
        sqlx::query(
            r#"
INSERT INTO activity (
    user_id,
    kind,
    status,
    source_id,
    item_key,
    run_id,
    write_id,
    title,
    summary,
    attempt
)
SELECT
    $1 AS user_id,
    'write' AS kind,
    status,
    source_id,
    item_key,
    run_id,
    id AS write_id,
    title,
    resolution AS summary,
    attempts AS attempt
FROM sync_writes WHERE id = $2
"#,
        )
        .bind(user_id)
        .bind(write)
        .execute(&mut *tx)
        .await?;
        settle(&mut tx, run).await?;
        tx.commit().await?;
        self.run(user_id, run).await
    }

    pub async fn complete_write(
        &self,
        write: &ClaimedWrite,
        status: WriteStatus,
        error: Option<&str>,
        revised: Option<&ProposedWrite>,
        receipts: &[super::EffectReceipt],
        observed: Option<&(SourceTarget, Item, bool)>,
    ) -> Result<(), SyncError> {
        let mut tx = self.0.begin().await?;
        sqlx::query("SELECT id FROM sync_runs WHERE id = $1 FOR UPDATE")
            .bind(write.run_id)
            .execute(&mut *tx)
            .await?;
        let updated = sqlx::query(
            r#"
UPDATE sync_writes
SET
    resolution = CASE
        WHEN $2 = 'applied' AND $3::text IS NOT NULL THEN $3
        WHEN
            $2 = 'applied' AND status = 'queued'
            THEN 'The values already matched. No change was sent.'
        WHEN
            $2 = 'applied' AND status = 'reading_back'
            THEN 'The values match. Trakkin may not have made the change.'
        WHEN
            $2 = 'uncertain' AND acknowledged_at IS NOT NULL
            THEN 'Unknown outcome acknowledged. No retry authorized.'
        ELSE NULL
    END,
    status = $2,
    error = CASE WHEN $2 <> 'applied' THEN $3 END,
    outcome = CASE
        WHEN $2 = 'uncertain' THEN 'unknown'
        WHEN $2 = 'failed' THEN 'rejected'
        WHEN $2 = 'applied' THEN 'unchanged'
    END,
    effect_receipts = $8,
    impact = COALESCE($9, impact),
    title = COALESCE($10, title),
    delivery_lease = NULL,
    document = COALESCE(
        $4,
        document
    )
WHERE
    id = $1
    AND status = $6
    AND attempts = $5
    AND delivery_lease = $7
    AND EXISTS (
        SELECT 1 FROM sync_deliveries d
        WHERE
            d.source_id = sync_writes.source_id AND d.lease = $7
            AND d.expires_at > CURRENT_TIMESTAMP
    )
"#,
        )
        .bind(write.id)
        .bind(status)
        .bind(error)
        .bind(revised.map(Json))
        .bind(write.attempts)
        .bind(write.status)
        .bind(write.lease)
        .bind(Json(receipts))
        .bind(revised.map(super::planning::review_impact))
        .bind(revised.map(|write| &write.title))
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
        let mut changed = false;
        if let Some((target, item, mutated)) = observed {
            let proven: bool = sqlx::query_scalar(
                "SELECT coalesce(before_revision = i.valid_from, false)
                FROM sync_writes w JOIN catalog_items i USING (source_id, item_key)
                WHERE w.id = $1 FOR UPDATE OF i",
            )
            .bind(write.id)
            .fetch_one(&mut *tx)
            .await?;
            changed = *mutated && proven && write.status == WriteStatus::Dispatching;
            crate::storage::catalog::record_observation(
                &mut tx,
                target,
                item,
                changed.then_some((write.id, write.document.fields.as_slice())),
            )
            .await?;
            sqlx::query(
                r#"
UPDATE sync_writes w SET
    after_revision = i.valid_from,
    outcome = CASE
        WHEN $2 AND w.before_revision <> i.valid_from THEN 'changed'
        WHEN w.status = 'uncertain' THEN 'unknown'
        WHEN $3 THEN 'observed'
        ELSE 'unchanged'
    END
FROM catalog_items i
WHERE w.id = $1 AND w.source_id = i.source_id AND w.item_key = i.item_key
"#,
            )
            .bind(write.id)
            .bind(changed)
            .bind(write.status == WriteStatus::ReadingBack || error.is_some() || *mutated)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query(
            r#"
INSERT INTO activity (
    user_id,
    kind, status, source_id, item_key, run_id, write_id,
    title, summary, details
)
VALUES ($1, 'write', $2, $3, $4, $5, $6, $7, $8, $9)
"#,
        )
        .bind(write.user_id)
        .bind(status)
        .bind(write.source_id)
        .bind(&write.document.item_key)
        .bind(write.run_id)
        .bind(write.id)
        .bind(&write.document.title)
        .bind(error)
        .bind(
            (!write.document.affects(Selection::Notes)
                && !write.document.before.iter().any(|v| v.field == Field::Note))
            .then_some(Json(&write.document)),
        )
        .execute(&mut *tx)
        .await?;
        if write.status == WriteStatus::Dispatching
            && !write.document.events.is_empty()
            && matches!(
                status,
                WriteStatus::Failed | WriteStatus::Review | WriteStatus::Cancelled
            )
        {
            release_event(&mut tx, write.id).await?;
        }
        if status == WriteStatus::Applied {
            super::work::verify(&mut tx, write.run_id).await?;
            for lock in write
                .document
                .locks
                .iter()
                .filter(|_| changed || write.document.origin == WriteOrigin::Edit)
            {
                save_lock(&mut tx, write.source_id, lock).await?;
            }
            if write.document.origin == WriteOrigin::Policy {
                let tracking = FieldValue::tracking(true);
                for field in write
                    .document
                    .fields
                    .iter()
                    .chain((write.document.operation == Operation::Create).then_some(&tracking))
                {
                    let key = field_key(&field.field);
                    let lock: Option<Json<Lock>> = sqlx::query_scalar(
                        r#"
SELECT document FROM catalog_locks
WHERE
    catalog = (SELECT catalog FROM sync_catalogs WHERE id = $1)
    AND item_key = $2 AND field_key = $3
FOR UPDATE
"#,
                    )
                    .bind(write.source_id)
                    .bind(&write.document.item_key)
                    .bind(&key)
                    .fetch_optional(&mut *tx)
                    .await?;
                    if let Some(Json(lock)) = lock
                        && matches!(lock.mode, super::LockMode::UntilSourcesChange)
                        && lock.baseline.as_ref().map(|b| &b.value) != Some(&field.value)
                    {
                        sqlx::query(
                            r#"
DELETE FROM catalog_locks
WHERE
    catalog = (SELECT catalog FROM sync_catalogs WHERE id = $1)
    AND item_key = $2 AND field_key = $3
"#,
                        )
                        .bind(write.source_id)
                        .bind(&write.document.item_key)
                        .bind(key)
                        .execute(&mut *tx)
                        .await?;
                    }
                }
            }
        }
        settle(&mut tx, write.run_id).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Makes room for a reviewed preview, because a policy has at most one open run.
async fn replace_open_run(tx: &mut PgConnection, run: Uuid) -> Result<(), SyncError> {
    let open: Option<(Uuid, RunStatus)> = sqlx::query_as(
        r#"
SELECT other.id, other.status
FROM sync_runs run
JOIN sync_runs other ON other.policy_id = run.policy_id AND other.id <> run.id
WHERE
    run.id = $1
    AND other.status IN ('queued', 'planning', 'awaiting_review', 'applying')
FOR UPDATE OF other
"#,
    )
    .bind(run)
    .fetch_optional(&mut *tx)
    .await?;
    match open {
        Some((_, RunStatus::Applying)) => Err(SyncError::Invalid(
            "Another run of this policy is still sending changes. Wait for it to finish, then preview again.".into(),
        )),
        Some((other, _)) => cancel(tx, other, Some("You reviewed a newer preview instead.")).await,
        None => Ok(()),
    }
}

async fn cancel(tx: &mut PgConnection, run: Uuid, reason: Option<&str>) -> Result<(), SyncError> {
    sqlx::query(
        r#"
UPDATE sync_runs
SET status = 'cancelled', planning_lease = NULL, planning_until = NULL
WHERE id = $1
"#,
    )
    .bind(run)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        r#"
UPDATE sync_writes
SET status = 'cancelled', error = coalesce($2, error)
WHERE
    run_id = $1
    AND status IN ('review', 'queued')
"#,
    )
    .bind(run)
    .bind(reason)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

pub(super) async fn settle(tx: &mut PgConnection, run: Uuid) -> Result<(), sqlx::Error> {
    let previous: RunStatus = sqlx::query_scalar("SELECT status FROM sync_runs WHERE id = $1")
        .bind(run)
        .fetch_one(&mut *tx)
        .await?;
    let status: Option<RunStatus> = sqlx::query_scalar(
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
                    AND status IN (
                        'queued', 'dispatching',
                        'reading_back'
                    )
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
                    AND status IN ('failed', 'uncertain', 'blocked')
            ) THEN 'failed'
        WHEN
            NOT EXISTS
            (
                SELECT 1
                FROM sync_writes
                WHERE
                    run_id = $1
                    AND status <> 'cancelled'
            ) THEN 'cancelled'
        ELSE 'completed'
    END
WHERE
    id = $1
    AND status <> 'cancelled'
RETURNING status
"#,
    )
    .bind(run)
    .fetch_optional(&mut *tx)
    .await?;
    if status.is_some_and(|status| status != previous && status != RunStatus::Applying) {
        record_activity(tx, run, None).await?;
    }
    Ok(())
}

pub(super) async fn release_event(tx: &mut PgConnection, write: Uuid) -> Result<(), SyncError> {
    sqlx::query(
        "DELETE FROM sync_event_dispatches
WHERE write_id = $1 AND native_event_id IS NULL",
    )
    .bind(write)
    .execute(tx)
    .await?;
    Ok(())
}
