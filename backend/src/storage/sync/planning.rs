use serde::Serialize;
use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    EffectReceipt, Error, RunDetail, RunStatus, SyncStore, WriteStatus, findings::insert_findings,
    runs::record_activity,
};
use crate::{
    models::{
        catalog::{Field, ItemValue, Selection},
        sync::{
            ContentEvidence, Operation, Policy, ProposedWrite, RecoveryRequest, Rules, WriteOrigin,
        },
    },
    services::sync::{FindingKind, Findings, Preview},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[schema(
    description = "Why Trakkin queued the run. `edit` identifies a direct change to a single item."
)]
pub enum RunTrigger {
    Manual,
    Schedule,
    SourceChange,
    MappingUpdate,
    PolicySave,
    Edit,
    Recovery,
}

#[derive(Clone, Copy, Debug, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
enum PlanMode {
    Preview,
    Review,
    Apply,
}

#[derive(FromRow)]
pub struct PlanningRun {
    pub id: Uuid,
    pub user_id: Uuid,
    pub policy_id: Option<Uuid>,
    pub policy_revision: i64,
    #[sqlx(json(nullable))]
    pub recovery: Option<RecoveryRequest>,
    trigger: RunTrigger,
    lease: Uuid,
    mode: PlanMode,
}

#[derive(FromRow)]
struct DuePolicy {
    user_id: Uuid,
    #[sqlx(flatten)]
    policy: Policy,
    scheduled_at: Option<OffsetDateTime>,
    pending_at: Option<OffsetDateTime>,
    pending_trigger: Option<RunTrigger>,
    pending_review: bool,
}

#[derive(Serialize)]
struct WriteEntry<'a> {
    destination: Uuid,
    item_key: &'a str,
    title: &'a str,
    impact: Vec<&'static str>,
    document: &'a ProposedWrite,
    digest: Option<String>,
}

impl PlanMode {
    fn new(preview: bool, review: bool) -> Self {
        match (preview, review) {
            (true, _) => Self::Preview,
            (false, true) => Self::Review,
            (false, false) => Self::Apply,
        }
    }

    fn status(self, empty: bool) -> RunStatus {
        match (self, empty) {
            (Self::Preview, _) => RunStatus::Previewed,
            (_, true) => RunStatus::Completed,
            (Self::Review, false) => RunStatus::AwaitingReview,
            (Self::Apply, false) => RunStatus::Applying,
        }
    }
}

impl SyncStore {
    pub async fn queue_run(
        &self,
        user_id: Uuid,
        policy_id: Uuid,
        preview: bool,
    ) -> Result<RunDetail, Error> {
        let mut tx = self.0.begin().await?;
        let policy = sqlx::query_as(
            r#"
SELECT id, revision, name, enabled, review, schedule, request
FROM sync_policies
WHERE id = $1 AND user_id = $2
FOR UPDATE
"#,
        )
        .bind(policy_id)
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Changed)?;
        let run = enqueue(&mut tx, user_id, &policy, RunTrigger::Manual, preview)
            .await?
            .ok_or(Error::ActiveRun)?;
        super::work::refresh_sources(&mut tx, policy.id).await?;
        tx.commit().await?;
        self.run(user_id, run).await
    }

    pub async fn queue_due(&self) -> Result<bool, Error> {
        let mut tx = self.0.begin().await?;
        let now = OffsetDateTime::now_utc();
        let due: Option<DuePolicy> = sqlx::query_as(
            r#"
SELECT
    p.user_id, p.id, p.revision, p.name, p.enabled, p.review,
    p.schedule, p.request, p.next_run_at AS scheduled_at,
    p.pending_at, p.pending_trigger, p.pending_review
FROM sync_policies p
WHERE
    p.enabled AND (
        LEAST(p.next_run_at, p.pending_at) <= $1
        OR EXISTS (
            SELECT 1 FROM sync_policy_sources d
            WHERE
                d.policy_id = p.id AND d.role = 'destination'
                AND d.verified < d.requested AND d.retry_at <= $1
        )
    )
    AND (NOT p.pending_review OR p.pending_at <= $1)
    AND NOT EXISTS (
        SELECT 1 FROM sync_policy_sources m
        JOIN sources s ON s.id = m.source_id
        LEFT JOIN connection_discoveries d ON d.connection_id = s.connection_id
        WHERE m.policy_id = p.id AND (
            NOT d.terminal OR (
                m.role = 'source' AND EXISTS (
                    SELECT 1 FROM catalog_scans scan
                    WHERE
                        scan.source_id = m.source_id
                        AND scan.status IN ('queued', 'running')
                )
            )
        )
    )
    AND NOT EXISTS (
        SELECT 1
        FROM sync_policy_sources l
        JOIN sync_catalogs s ON s.id = l.source_id
        JOIN recovery_catalogs g ON g.catalog = s.catalog
        WHERE l.policy_id = p.id
    )
    AND NOT EXISTS (
        SELECT 1
        FROM sync_runs r
        WHERE
            r.policy_id = p.id
            AND r.status IN (
                'queued', 'planning', 'awaiting_review', 'applying'
            )
    )
ORDER BY LEAST(p.next_run_at, p.pending_at), p.id
FOR UPDATE OF p SKIP LOCKED
LIMIT 1
"#,
        )
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(due) = due else { return Ok(false) };
        let mut policy = due.policy;
        let schedule_due = due.scheduled_at.filter(|next| *next <= now);
        let pending_due = due.pending_at.filter(|next| *next <= now);
        let trigger = match (schedule_due, pending_due) {
            (Some(scheduled), Some(pending)) if scheduled <= pending => RunTrigger::Schedule,
            (_, Some(_)) => due.pending_trigger.unwrap_or(RunTrigger::PolicySave),
            (Some(_), None) => RunTrigger::Schedule,
            (None, None) => RunTrigger::SourceChange,
        };
        let next = if schedule_due.is_some() {
            policy
                .draft
                .schedule
                .next(now)
                .map_err(|error| Error::Invalid(error.to_string()))?
        } else {
            due.scheduled_at
        };
        policy.draft.review |= due.pending_review;
        // SKIP LOCKED can see a newly unlocked policy while the subqueries still see the old snapshot.
        if enqueue(&mut tx, due.user_id, &policy, trigger, false)
            .await?
            .is_none()
        {
            return Ok(false);
        }
        sqlx::query(
            r#"
UPDATE sync_policies
SET
    next_run_at = $2,
    pending_review = FALSE,
    pending_at = CASE WHEN pending_at <= $3 THEN NULL ELSE pending_at END,
    pending_trigger
    = CASE WHEN pending_at <= $3 THEN NULL ELSE pending_trigger END
WHERE id = $1
"#,
        )
        .bind(policy.id)
        .bind(next)
        .bind(now)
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
    FROM sync_runs run
    WHERE
        (
            status = 'queued' AND NOT EXISTS (
                SELECT 1
                FROM sync_policy_sources m
                JOIN catalog_scans scan ON scan.source_id = m.source_id
                WHERE
                    m.policy_id = run.policy_id AND m.role = 'source'
                    AND scan.status IN ('queued', 'running')
                    AND scan.requested_at
                    > current_timestamp - INTERVAL '10 minutes'
            )
        )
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
    r.user_id,
    r.policy_id,
    COALESCE(r.policy_revision, 0) AS policy_revision,
    r.trigger,
    r.recovery,
    r.planning_lease AS lease, r.plan_mode AS mode
"#,
        )
        .fetch_optional(&self.0)
        .await?)
    }

    pub(crate) async fn planning_baseline(
        &self,
        run: &PlanningRun,
    ) -> Result<Option<ContentEvidence>, Error> {
        if run.trigger != RunTrigger::SourceChange || !matches!(run.mode, PlanMode::Apply) {
            return Ok(None);
        }
        let previous: Option<Json<ContentEvidence>> = sqlx::query_scalar(
            r#"
WITH previous AS (
    SELECT id, status, content_evidence
    FROM sync_runs
    WHERE
        user_id = $4 AND policy_id = $1 AND policy_revision = $2
        AND id <> $3 AND plan_mode <> 'preview'
    ORDER BY created_at DESC, id DESC
    LIMIT 1
)

SELECT r.content_evidence
FROM previous r
WHERE
    r.status = 'completed' AND r.content_evidence IS NOT NULL
    AND NOT EXISTS (
        SELECT 1 FROM sync_finding_groups f
        WHERE f.run_id = r.id AND f.kind = 'locked'
    )
    AND NOT EXISTS (
        SELECT 1 FROM sync_writes w
        WHERE w.run_id = r.id AND w.status = 'skipped'
    )
    AND NOT EXISTS (
        SELECT 1 FROM sync_policy_sources d
        LEFT JOIN sync_run_destinations target
            ON target.source_id = d.source_id AND target.run_id = r.id
        WHERE
            d.policy_id = $1 AND d.role = 'destination'
            AND (target.generation IS NULL OR target.generation > d.verified)
    )
"#,
        )
        .bind(run.policy_id)
        .bind(run.policy_revision)
        .bind(run.id)
        .bind(run.user_id)
        .fetch_optional(&self.0)
        .await?;
        Ok(previous
            .map(|row| row.0)
            .filter(|checkpoint| checkpoint.compatible()))
    }

    pub async fn finish_plan(
        &self,
        run: &PlanningRun,
        plan: Result<Preview, String>,
    ) -> Result<(), Error> {
        let mut tx = self.0.begin().await?;
        let live_revision: Option<i64> = sqlx::query_scalar(
            r#"
SELECT revision FROM sync_policies WHERE id = $1 FOR SHARE
"#,
        )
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
        let mut mode = run.mode;
        let mut plan = plan;
        if matches!(mode, PlanMode::Apply)
            && let Ok(preview) = &mut plan
            && !preview.writes.is_empty()
            && let Some(evidence) = &preview.evidence
        {
            let approved: Vec<(Uuid, Option<String>)> = sqlx::query_as(
                "SELECT source_id, approved_profile
FROM sync_policy_sources WHERE policy_id = $1",
            )
            .bind(run.policy_id)
            .fetch_all(&mut *tx)
            .await?;
            if evidence.basis.iter().any(|item| {
                item.profile.is_none()
                    || !approved
                        .iter()
                        .any(|(source, profile)| *source == item.id && *profile == item.profile)
            }) {
                mode = PlanMode::Review;
                preview.findings.note(FindingKind::Safeguard, None, "The provider changed what it can update. Review the changes and save the policy again before resuming automatic runs.");
            }
        }
        let plan = if run.recovery.is_none() && live_revision != Some(run.policy_revision) {
            Err("The policy changed before planning finished".into())
        } else if plan
            .as_ref()
            .is_ok_and(|preview| preview.evidence.is_none() && !preview.writes.is_empty())
        {
            Err("Missing synchronization evidence".into())
        } else if matches!(run.mode, PlanMode::Apply)
            && plan.as_ref().is_ok_and(|preview| {
                preview
                    .evidence
                    .as_ref()
                    .is_some_and(|basis| basis.basis.iter().any(|library| library.incomplete))
            })
        {
            Err("Refresh incomplete sources before unattended synchronization".into())
        } else {
            plan
        };
        let (status, writes, findings, summary, evidence) = match plan {
            Ok(plan) => (
                mode.status(plan.writes.is_empty()),
                plan.writes,
                plan.findings,
                None,
                plan.evidence,
            ),
            Err(message) => {
                let mut findings = Findings::default();
                findings.note(FindingKind::PlanningFailed, None, &message);
                (RunStatus::Failed, Vec::new(), findings, Some(message), None)
            }
        };
        let status = if status == RunStatus::Applying
            && !writes.is_empty()
            && writes.iter().any(ProposedWrite::needs_review)
        {
            RunStatus::AwaitingReview
        } else {
            status
        };
        insert_writes(&mut tx, run.id, status, &writes, evidence.as_ref()).await?;
        insert_findings(&mut tx, run.id, &findings).await?;
        sqlx::query(
            r#"
UPDATE sync_runs
SET
    status = $2,
    review_token = GEN_RANDOM_UUID(),
    planning_lease = NULL,
    planning_until = NULL,
    content_evidence = $3
WHERE id = $1
"#,
        )
        .bind(run.id)
        .bind(status)
        .bind(evidence.map(Json))
        .execute(&mut *tx)
        .await?;
        if !matches!(run.mode, PlanMode::Preview) && status != RunStatus::Failed {
            super::work::verify(&mut tx, run.id).await?;
        }
        if status == RunStatus::Completed && run.trigger != RunTrigger::Manual {
            replace_uneventful_run(&mut tx, run.id).await?;
        }
        record_activity(&mut tx, run.id, summary.as_deref()).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn create_edit(
        &self,
        user_id: Uuid,
        write: ProposedWrite,
        evidence: ContentEvidence,
    ) -> Result<RunDetail, Error> {
        let mut tx = self.0.begin().await?;
        let run = crate::random_uuid()?;
        if write.origin != WriteOrigin::Edit
            || !evidence.basis.iter().any(|row| row.id == write.destination)
            || !super::evidence_current(&mut tx, user_id, &evidence, None).await?
        {
            return Err(Error::Changed);
        }
        let status = if write.needs_review() {
            RunStatus::AwaitingReview
        } else {
            RunStatus::Applying
        };
        sqlx::query(
            r#"
INSERT INTO sync_runs (
    id, user_id, name, rules, status, trigger, content_evidence
)
VALUES ($1, $2, 'Catalog edit', $3, $5, 'edit', $4)
"#,
        )
        .bind(run)
        .bind(user_id)
        .bind(Json(Rules::default()))
        .bind(Json(evidence))
        .bind(status)
        .execute(&mut *tx)
        .await?;
        insert_writes(&mut tx, run, status, &[write], None).await?;
        record_activity(&mut tx, run, None).await?;
        tx.commit().await?;
        self.run(user_id, run).await
    }
}

/// Keeps one entry for a series of automatic checks that found nothing to change.
async fn replace_uneventful_run(tx: &mut PgConnection, run: Uuid) -> Result<(), Error> {
    let replaced: Option<Uuid> = sqlx::query_scalar(
        r#"
WITH previous AS (
    SELECT earlier.id, earlier.status, earlier.trigger
    FROM sync_runs run
    JOIN sync_runs earlier
        ON earlier.policy_id = run.policy_id AND earlier.id <> run.id
    WHERE run.id = $1
    ORDER BY earlier.created_at DESC, earlier.id DESC
    LIMIT 1
)

DELETE FROM sync_runs r
USING previous
WHERE
    r.id = previous.id
    AND previous.status = 'completed' AND previous.trigger <> 'manual'
    AND NOT EXISTS (SELECT 1 FROM sync_writes w WHERE w.run_id = previous.id)
RETURNING r.id
"#,
    )
    .bind(run)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(replaced) = replaced {
        sqlx::query("DELETE FROM activity WHERE kind = 'run' AND run_id = $1")
            .bind(replaced)
            .execute(tx)
            .await?;
    }
    Ok(())
}

async fn enqueue(
    tx: &mut PgConnection,
    user_id: Uuid,
    policy: &Policy,
    trigger: RunTrigger,
    preview: bool,
) -> Result<Option<Uuid>, Error> {
    let id = crate::random_uuid()?;
    let inserted = sqlx::query(
        r#"
INSERT INTO sync_runs (
    id, user_id, policy_id, policy_revision, name, rules,
    status, plan_mode, trigger
) VALUES ($1, $2, $3, $4, $5, $6, 'queued', $7, $8)
ON CONFLICT (policy_id)
WHERE status IN ('queued', 'planning', 'applying', 'awaiting_review')
DO NOTHING
"#,
    )
    .bind(id)
    .bind(user_id)
    .bind(policy.id)
    .bind(policy.revision)
    .bind(&policy.draft.name)
    .bind(Json(&policy.draft.request.rules))
    .bind(PlanMode::new(preview, policy.draft.review))
    .bind(trigger)
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 0 {
        return Ok(None);
    }
    if !preview {
        super::work::capture(tx, policy.id, id).await?;
    }
    Ok(Some(id))
}

pub(super) fn review_impact(write: &ProposedWrite) -> Vec<&'static str> {
    [
        ("entry", write.operation == Operation::Create),
        ("entry_removal", write.operation == Operation::Remove),
        ("remove", write.removes_membership()),
        ("note", write.affects(Selection::Notes)),
        ("history", !write.events.is_empty()),
        (
            "undated",
            write.events.is_empty()
                && write.affects(Selection::History)
                && write.fields.iter().any(|field| {
                    field.field == Field::Completed && field.value == Some(ItemValue::Flag(true))
                }),
        ),
        (
            "clear",
            write.fields.iter().any(|field| field.value.is_none()),
        ),
        (
            "rating",
            write
                .fields
                .iter()
                .any(|field| field.field == Field::Rating),
        ),
        ("status", write.affects(Selection::Status)),
        (
            "completions",
            write.affects(Selection::Completions)
                || write.fields.iter().any(|field| {
                    field.field == Field::Completed && field.value == Some(ItemValue::Flag(false))
                }),
        ),
    ]
    .into_iter()
    .filter_map(|(name, applies)| applies.then_some(name))
    .collect()
}

async fn insert_writes(
    tx: &mut PgConnection,
    run: Uuid,
    status: RunStatus,
    writes: &[ProposedWrite],
    evidence: Option<&ContentEvidence>,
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
                impact: review_impact(write),
                document: write,
                digest: evidence
                    .and_then(|e| e.candidate_digest(write))
                    .map(hex::encode),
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
    impact,
    document,
    status,
    effect_receipts,
    candidate_digest
)
SELECT
    gen_random_uuid() AS id, $1 AS run_id, entries.destination,
    entries.item_key,
    entries.title,
    entries.impact,
    entries.document,
    $2 AS status,
    $4 AS effect_receipts,
    decode(entries.digest, 'hex') AS candidate_digest
FROM jsonb_to_recordset($3) AS entries (
    destination uuid,
    item_key text,
    title text,
    impact text[],
    document jsonb,
    digest text
)
"#,
        )
        .bind(run)
        .bind(status)
        .bind(Json(entries))
        .bind(Json(Vec::<EffectReceipt>::new()))
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}
