use sqlx::{FromRow, PgConnection};
use uuid::Uuid;

use super::{Error, WriteStatus, policies::check_routes, review::settle};
use crate::models::{
    catalog::Item,
    sync::{ContentEvidence, Policy, ProposedWrite, same_values},
};

#[derive(FromRow)]
pub(super) struct PermittedWrite {
    pub id: Uuid,
    #[sqlx(json)]
    pub document: ProposedWrite,
    #[sqlx(json)]
    pub item: Item,
}

#[derive(FromRow)]
struct RunEvidence {
    user_id: Uuid,
    #[sqlx(json(nullable))]
    content_evidence: Option<ContentEvidence>,
}

pub(super) async fn permitted_writes(
    tx: &mut PgConnection,
    run: Uuid,
    ids: Option<&[Uuid]>,
    status: WriteStatus,
) -> Result<Vec<PermittedWrite>, Error> {
    let mut writes: Vec<PermittedWrite> = sqlx::query_as(
        r#"
SELECT w.id, w.document, i.document AS item
FROM sync_writes w
JOIN catalog_items i
    ON
        i.source_id = w.source_id AND i.item_key = w.item_key
WHERE
    w.run_id = $1 AND w.status = $3 AND i.removed_at IS NULL
    AND ($2::UUID[] IS NULL OR w.id = ANY($2))
ORDER BY i.source_id, i.item_key
FOR UPDATE OF i
"#,
    )
    .bind(run)
    .bind(ids)
    .bind(status)
    .fetch_all(&mut *tx)
    .await?;
    writes.retain(|row| {
        let write = &row.document;
        write.interpretation == row.item.interpretation()
            && same_values(&row.item.observed(&write.fields), &write.before)
    });
    Ok(writes)
}

pub(super) async fn supersede(tx: &mut PgConnection, run: Uuid) -> Result<(), Error> {
    let changed = sqlx::query(
        r#"
UPDATE sync_writes
SET
    status = 'blocked', delivery_lease = NULL,
    error = 'The plan is out of date. Preview the policy again.'
WHERE run_id = $1 AND status IN ('review', 'queued')
"#,
    )
    .bind(run)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() > 0 {
        request_review(tx, run).await?;
        settle(tx, run).await?;
    }
    Ok(())
}

pub(super) async fn request_review(tx: &mut PgConnection, run: Uuid) -> Result<(), Error> {
    sqlx::query(
        r#"
UPDATE sync_policies p
SET
    pending_at = current_timestamp + INTERVAL '30 seconds',
    pending_trigger = coalesce(p.pending_trigger, 'source_change'),
    pending_review = TRUE
FROM sync_runs r
WHERE
    r.id = $1 AND r.policy_id = p.id AND p.enabled
    AND r.policy_revision = p.revision
"#,
    )
    .bind(run)
    .execute(tx)
    .await?;
    Ok(())
}

pub(super) async fn content_current(tx: &mut PgConnection, run: Uuid) -> Result<bool, Error> {
    let row: RunEvidence = sqlx::query_as(
        r#"
SELECT user_id, content_evidence
FROM sync_runs
WHERE id = $1
"#,
    )
    .bind(run)
    .fetch_one(&mut *tx)
    .await?;
    let Some(evidence) = row.content_evidence else {
        return Ok(false);
    };
    if !evidence.compatible() {
        return Ok(false);
    }
    sqlx::query("SELECT pg_advisory_xact_lock_shared(34122)")
        .execute(&mut *tx)
        .await?;
    let live: Option<Policy> = sqlx::query_as(
        r#"
SELECT p.id, p.revision, p.name, p.enabled, p.review, p.schedule, p.request
FROM sync_policies p
JOIN sync_runs r ON r.policy_id = p.id
WHERE r.id = $1 AND p.revision = r.policy_revision
FOR NO KEY UPDATE OF p
"#,
    )
    .bind(run)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(mut policy) = live else {
        return Ok(false);
    };
    policy.draft.enabled = true;
    match check_routes(tx, row.user_id, Some(policy.id), &policy.draft).await {
        Ok(()) => {}
        Err(Error::Invalid(_)) => return Ok(false),
        Err(error) => return Err(error),
    }
    let revision: String = sqlx::query_scalar("SELECT revision FROM mapping_evaluation FOR SHARE")
        .fetch_one(&mut *tx)
        .await?;
    if revision != evidence.mapping_revision {
        return Ok(false);
    }
    let sources = evidence.basis.iter().map(|row| row.id).collect::<Vec<_>>();
    let current =
        crate::storage::catalog::revisions(tx, row.user_id, &sources, &evidence.inputs, true)
            .await?;
    Ok(current.len() == evidence.basis.len()
        && current.iter().zip(&evidence.basis).all(|(now, prior)| {
            now.compatible(prior)
                && (now.observations == prior.observations || !evidence.inputs.contains(&now.id))
        }))
}
