use std::collections::BTreeMap;

use sqlx::{FromRow, PgConnection, types::Json};
use uuid::Uuid;

use super::{SyncError, WriteStatus, policies::check_routes, review::settle};
use crate::error::ApplicationError;
use crate::models::{
    catalog::Item,
    sync::{ContentEvidence, Lock, Plan, Policy, ProposedWrite, Route, same_values},
};

#[derive(FromRow)]
pub(super) struct PermittedWrite {
    pub id: Uuid,
    #[sqlx(json)]
    pub document: ProposedWrite,
    #[sqlx(json)]
    pub item: Item,
    valid_from: i64,
}

#[derive(FromRow)]
struct RunEvidence {
    user_id: Uuid,
    #[sqlx(json(nullable))]
    content_evidence: Option<ContentEvidence>,
    manual: bool,
}

enum Freshness {
    Current,
    Replayable,
    Invalid,
}

pub(super) async fn permitted_writes(
    tx: &mut PgConnection,
    run: Uuid,
    ids: Option<&[Uuid]>,
    status: WriteStatus,
) -> Result<Vec<PermittedWrite>, SyncError> {
    let mut writes: Vec<PermittedWrite> = sqlx::query_as(
        r#"
SELECT w.id, w.document, i.valid_from, i.document AS item
FROM sync_writes w
JOIN catalog_items i
    ON
        i.library_id = w.library_id AND i.item_key = w.item_key
WHERE
    w.run_id = $1 AND w.status = $3 AND i.removed_at IS NULL
    AND ($2::UUID[] IS NULL OR w.id = ANY($2))
ORDER BY i.library_id, i.item_key
FOR UPDATE OF i
"#,
    )
    .bind(run)
    .bind(ids)
    .bind(status)
    .fetch_all(&mut *tx)
    .await?;
    let locks: Vec<(Uuid, Json<Lock>)> = sqlx::query_as(
        r#"
SELECT w.id, l.document
FROM catalog_locks l
JOIN sync_catalogs s USING (catalog)
JOIN sync_writes w
    ON w.library_id = s.id AND w.item_key = l.item_key
WHERE
    w.run_id = $1 AND w.status = $3
    AND ($2::UUID[] IS NULL OR w.id = ANY($2))
"#,
    )
    .bind(run)
    .bind(ids)
    .bind(status)
    .fetch_all(&mut *tx)
    .await?;
    let mut grouped = BTreeMap::<_, Vec<_>>::new();
    for (id, Json(lock)) in locks {
        grouped.entry(id).or_default().push(lock);
    }
    writes.retain(|row| {
        let write = &row.document;
        write
            .guard_revision
            .is_none_or(|revision| revision == row.valid_from)
            && same_values(&write.guarded_values(&row.item), &write.before)
            && grouped
                .get(&row.id)
                .is_none_or(|locks| !write.blocked(locks))
    });
    Ok(writes)
}

pub(super) async fn supersede(tx: &mut PgConnection, run: Uuid) -> Result<(), SyncError> {
    let changed = sqlx::query(
        r#"
UPDATE sync_writes w
SET
    status = CASE
        WHEN r.trigger IN ('edit', 'recovery') THEN 'blocked' ELSE 'cancelled'
    END,
    delivery_lease = NULL,
    error
    = 'The policy or its libraries have changed since this was planned.'
FROM sync_runs r
WHERE w.run_id = $1 AND r.id = w.run_id AND w.status IN ('review', 'queued')
"#,
    )
    .bind(run)
    .execute(&mut *tx)
    .await?;
    if changed.rows_affected() > 0 {
        settle(tx, run).await?;
    }
    Ok(())
}

async fn load(tx: &mut PgConnection, run: Uuid) -> Result<RunEvidence, SyncError> {
    Ok(sqlx::query_as(
        r#"
SELECT user_id, content_evidence, trigger IN ('edit', 'recovery') AS manual
FROM sync_runs
WHERE id = $1
"#,
    )
    .bind(run)
    .fetch_one(tx)
    .await?)
}

/// Library changes don't void an approval, because delivery plans each change again before sending it.
pub(super) async fn approvable(tx: &mut PgConnection, run: Uuid) -> Result<bool, SyncError> {
    let row = load(tx, run).await?;
    let Some(evidence) = row.content_evidence else {
        return Ok(false);
    };
    let policy_run = (!row.manual).then_some(run);
    Ok(match check(tx, row.user_id, &evidence, policy_run).await? {
        Freshness::Current => true,
        Freshness::Replayable => !row.manual,
        Freshness::Invalid => false,
    })
}

pub(super) async fn evidence_current(
    tx: &mut PgConnection,
    user_id: Uuid,
    evidence: &ContentEvidence,
    policy_run: Option<Uuid>,
) -> Result<bool, SyncError> {
    Ok(matches!(
        check(tx, user_id, evidence, policy_run).await?,
        Freshness::Current
    ))
}

pub(super) async fn dispatchable(
    tx: &mut PgConnection,
    run: Uuid,
    ids: &[Uuid],
    replay: impl AsyncFnOnce(
        &mut PgConnection,
        Uuid,
        &Route,
        &[String],
    ) -> Result<Plan, ApplicationError>,
) -> Result<Option<Vec<Uuid>>, SyncError> {
    let RunEvidence {
        user_id,
        manual,
        content_evidence,
    } = load(tx, run).await?;
    let Some(evidence) = content_evidence else {
        return Ok(None);
    };
    match check(tx, user_id, &evidence, (!manual).then_some(run)).await? {
        Freshness::Current => return Ok(Some(ids.to_vec())),
        Freshness::Replayable if !manual => {}
        Freshness::Replayable | Freshness::Invalid => return Ok(None),
    }
    let Some(route) = evidence.route.as_ref() else {
        return Ok(None);
    };
    let rows: Vec<(Uuid, Json<ProposedWrite>, Vec<u8>)> = sqlx::query_as(
        r#"
SELECT id, document, candidate_digest
FROM sync_writes
WHERE run_id = $1 AND id = ANY($2) AND candidate_digest IS NOT NULL
"#,
    )
    .bind(run)
    .bind(ids)
    .fetch_all(&mut *tx)
    .await?;
    if rows.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let references = rows
        .iter()
        .flat_map(|(_, write, _)| write.references.iter().cloned())
        .collect::<Vec<_>>();
    // Recheck against the same snapshot that will authorize dispatch.
    let Ok(current) = replay(tx, user_id, route, &references).await else {
        return Ok(None);
    };
    let Some(fresh) = current.evidence else {
        return Ok(None);
    };
    let mut valid = Vec::new();
    for (id, Json(write), prior) in rows {
        if fresh.candidate_digest(&write) == Some(prior.as_slice())
            && current.writes.iter().any(|next| write.still_proposed(next))
        {
            valid.push(id);
        }
    }
    Ok(Some(valid))
}

async fn check(
    tx: &mut PgConnection,
    user_id: Uuid,
    evidence: &ContentEvidence,
    policy_run: Option<Uuid>,
) -> Result<Freshness, SyncError> {
    if !evidence.compatible() {
        return Ok(Freshness::Invalid);
    }
    if let Some(run) = policy_run {
        sqlx::query("SELECT pg_advisory_xact_lock_shared(34122)")
            .execute(&mut *tx)
            .await?;
        let live: Option<Policy> = sqlx::query_as(
            r#"
SELECT p.id, p.revision, p.name, p.enabled, p.review, p.route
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
            return Ok(Freshness::Invalid);
        };
        policy.draft.enabled = true;
        match check_routes(tx, user_id, Some(policy.id), &policy.draft).await {
            Ok(()) => {}
            Err(SyncError::Invalid(_)) => return Ok(Freshness::Invalid),
            Err(error) => return Err(error),
        }
    }
    if !evidence.baseline_policies.is_empty() {
        sqlx::query("SELECT pg_advisory_xact_lock(34122)")
            .execute(&mut *tx)
            .await?;
        let destinations = evidence
            .basis
            .iter()
            .filter(|row| !evidence.inputs.contains(&row.id))
            .map(|row| row.id)
            .collect::<Vec<_>>();
        let policies: Vec<(Uuid, i64)> = sqlx::query_as(
            r#"
SELECT p.id, p.revision
FROM sync_policies p
JOIN sync_policy_libraries s ON s.policy_id = p.id
WHERE p.enabled AND s.library_id = ANY($1) AND s.role = 'destination'
ORDER BY p.id
FOR SHARE OF p
"#,
        )
        .bind(destinations)
        .fetch_all(&mut *tx)
        .await?;
        if policies.into_iter().collect::<BTreeMap<_, _>>() != evidence.baseline_policies {
            return Ok(Freshness::Invalid);
        }
    }
    let mut mappings_changed = false;
    if policy_run.is_some() || !evidence.baseline_policies.is_empty() {
        let revision: String =
            sqlx::query_scalar("SELECT revision FROM mapping_evaluation FOR SHARE")
                .fetch_one(&mut *tx)
                .await?;
        mappings_changed = revision != evidence.mapping_revision;
    }
    let sources = evidence.basis.iter().map(|row| row.id).collect::<Vec<_>>();
    let current =
        crate::storage::catalog::revisions(tx, user_id, &sources, &evidence.inputs, true).await?;
    if current.len() != evidence.basis.len() {
        return Ok(Freshness::Invalid);
    }
    let mut replay = mappings_changed;
    for (now, prior) in current.iter().zip(&evidence.basis) {
        if !now.compatible(prior) {
            return Ok(Freshness::Invalid);
        }
        replay |= (now.addresses != prior.addresses
            && (policy_run.is_some()
                || evidence.inputs.contains(&now.id)
                || evidence.coverage.is_none()))
            || (evidence.inputs.contains(&now.id) && now.observations != prior.observations);
    }
    Ok(if replay {
        Freshness::Replayable
    } else {
        Freshness::Current
    })
}
