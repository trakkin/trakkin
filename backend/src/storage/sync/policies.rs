use std::collections::BTreeMap;

use sqlx::{FromRow, PgConnection, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Error, RunTrigger, SyncStore};
use crate::models::{
    catalog::Profile,
    sync::{Policy, PolicyDraft, Selection, validate_routes},
};

const POLICIES: &str = r#"
SELECT
    p.id, p.revision, p.name, p.enabled, p.review, p.schedule, p.request,
    LEAST(p.next_run_at, p.pending_at) AS next_run_at,
    (
        SELECT jsonb_build_object('id', r.id, 'status', r.status)
        FROM sync_runs r
        WHERE
            r.policy_id = p.id AND r.user_id = p.user_id
            AND r.status IN ('queued', 'planning', 'applying', 'awaiting_review')
    ) AS active_run
FROM sync_policies p
WHERE p.user_id = $1 AND ($2 IS NULL OR p.id = $2)
ORDER BY LOWER(p.name), p.id
"#;

#[derive(FromRow)]
struct Library {
    id: Uuid,
    user_id: Uuid,
    catalog: String,
    #[sqlx(json(nullable))]
    profile: Option<Profile>,
}

impl SyncStore {
    pub async fn policies(&self, user_id: Uuid) -> Result<Vec<Policy>, Error> {
        Ok(sqlx::query_as(POLICIES)
            .bind(user_id)
            .bind(None::<Uuid>)
            .fetch_all(&self.0)
            .await?)
    }

    pub async fn policy(&self, user_id: Uuid, id: Uuid) -> Result<Policy, Error> {
        sqlx::query_as(POLICIES)
            .bind(user_id)
            .bind(id)
            .fetch_optional(&self.0)
            .await?
            .ok_or(Error::Changed)
    }

    pub async fn save_policy(
        &self,
        user_id: Uuid,
        existing: Option<(Uuid, i64)>,
        draft: PolicyDraft,
        profiles: &BTreeMap<Uuid, Profile>,
    ) -> Result<Policy, Error> {
        let now = OffsetDateTime::now_utc();
        let next = draft.schedule.next(now)?.filter(|_| draft.enabled);
        let pending = draft.enabled.then(|| now + time::Duration::seconds(30));
        let mut tx = self.0.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(34122)")
            .execute(&mut *tx)
            .await?;
        check_routes(&mut tx, user_id, existing.map(|entry| entry.0), &draft).await?;
        if draft.enabled {
            let required = draft
                .request
                .sources
                .iter()
                .chain(&draft.request.destinations)
                .copied()
                .collect::<Vec<_>>();
            let pending: bool = sqlx::query_scalar(
                r#"
SELECT EXISTS(
    SELECT 1 FROM catalog_source_updates
    WHERE source_id = ANY($1) AND restore_pending
)
"#,
            )
            .bind(required)
            .fetch_one(&mut *tx)
            .await?;
            if pending {
                return Err(Error::Invalid("Reconnect the restored libraries and run a full scan. Check any unconfirmed changes before enabling this policy.".into()));
            }
        }
        crate::models::sync::validate_support(&draft, profiles).map_err(Error::Invalid)?;
        let id = if let Some((id, revision)) = existing {
            sqlx::query_scalar(
                r#"
UPDATE sync_policies
SET
    revision = revision + 1,
    name = $4,
    enabled = $5,
    review = $6,
    schedule = $7,
    request = $8,
    next_run_at = $9,
    pending_at = $10,
    pending_review = FALSE,
    pending_trigger = $11
WHERE
    user_id = $1
    AND id = $2
    AND revision = $3
RETURNING id
"#,
            )
            .bind(user_id)
            .bind(id)
            .bind(revision)
            .bind(&draft.name)
            .bind(draft.enabled)
            .bind(draft.review)
            .bind(Json(&draft.schedule))
            .bind(Json(&draft.request))
            .bind(next)
            .bind(pending)
            .bind(draft.enabled.then_some(RunTrigger::PolicySave))
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::Changed)?
        } else {
            let id = crate::random_uuid()?;
            sqlx::query(
                r#"
INSERT INTO sync_policies (
    id, user_id, name, enabled, review, schedule, request,
    next_run_at, pending_at, pending_trigger
)
VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
"#,
            )
            .bind(id)
            .bind(user_id)
            .bind(&draft.name)
            .bind(draft.enabled)
            .bind(draft.review)
            .bind(Json(&draft.schedule))
            .bind(Json(&draft.request))
            .bind(next)
            .bind(pending)
            .bind(draft.enabled.then_some(RunTrigger::PolicySave))
            .execute(&mut *tx)
            .await?;
            id
        };
        sqlx::query("DELETE FROM sync_policy_sources WHERE policy_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for (role, sources) in [
            ("source", &draft.request.sources),
            ("destination", &draft.request.destinations),
        ] {
            sqlx::query(
                r#"
INSERT INTO sync_policy_sources (
    policy_id,
    source_id, role, position, approved_profile, requested, removal_baseline
)
SELECT
    $1 AS policy_id, source_id, $2 AS role, position, approved_profile,
    CASE WHEN $2 = 'destination' THEN 1 ELSE 0 END AS requested,
    (
        SELECT revision
        FROM catalog_source_updates u
        WHERE u.source_id = members.source_id
    ) AS removal_baseline
FROM
    UNNEST($3::UUID[], $4::TEXT[]) WITH
    ORDINALITY AS members (source_id, approved_profile, position)
"#,
            )
            .bind(id)
            .bind(role)
            .bind(sources)
            .bind(
                sources
                    .iter()
                    .map(|id| profiles.get(id).map(Profile::fingerprint))
                    .collect::<Vec<_>>(),
            )
            .execute(&mut *tx)
            .await?;
        }
        let policy = sqlx::query_as(POLICIES)
            .bind(user_id)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(policy)
    }

    pub async fn remove_policy(&self, user_id: Uuid, id: Uuid) -> Result<(), Error> {
        sqlx::query("DELETE FROM sync_policies WHERE user_id = $1 AND id = $2")
            .bind(user_id)
            .bind(id)
            .execute(&self.0)
            .await?;
        Ok(())
    }

    pub async fn schedule_mapping_changes(&self) -> Result<(), Error> {
        sqlx::query(
            r#"
UPDATE sync_policies
SET
    pending_at = CASE
        WHEN mapping_revision IS NULL THEN pending_at
        ELSE COALESCE(pending_at, CURRENT_TIMESTAMP + INTERVAL '30 seconds')
    END, pending_trigger = CASE
        WHEN mapping_revision IS NULL THEN pending_trigger
        ELSE 'mapping_update'
    END, mapping_revision = evaluation.revision
FROM mapping_evaluation evaluation
WHERE enabled AND mapping_revision IS DISTINCT FROM evaluation.revision
"#,
        )
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn schedule_source_changes(&self) -> Result<(), Error> {
        sqlx::query(
            r#"
WITH changed AS (
    UPDATE sync_policy_sources members
    SET input_revision = updates.revision
    FROM catalog_source_updates updates
    WHERE
        members.role = 'source'
        AND updates.source_id = members.source_id
        AND members.input_revision < updates.revision
    RETURNING members.policy_id
)

UPDATE sync_policies p
SET
    pending_at
    = COALESCE(p.pending_at, CURRENT_TIMESTAMP + INTERVAL '30 seconds'),
    pending_trigger = 'source_change'
WHERE p.enabled AND p.id IN (SELECT policy_id FROM changed)
"#,
        )
        .execute(&self.0)
        .await?;
        Ok(())
    }
}

pub(super) async fn check_routes(
    tx: &mut PgConnection,
    user_id: Uuid,
    existing: Option<Uuid>,
    draft: &PolicyDraft,
) -> Result<(), Error> {
    let policies: Vec<Policy> = sqlx::query_as(
        "SELECT id, revision, name, enabled, review, schedule, request
FROM sync_policies WHERE enabled",
    )
    .fetch_all(&mut *tx)
    .await?;
    let required = policies
        .iter()
        .map(|policy| &policy.draft)
        .chain(std::iter::once(draft))
        .flat_map(|policy| {
            policy
                .request
                .sources
                .iter()
                .chain(&policy.request.destinations)
        })
        .copied()
        .collect::<Vec<_>>();
    let rows: Vec<Library> = sqlx::query_as(
        r#"
SELECT
    s.id, c.user_id, u.profile, s.catalog
FROM sync_catalogs s
JOIN catalog_source_updates u ON u.source_id = s.id
JOIN connections c ON c.id = s.connection_id
WHERE s.removed_at IS NULL AND s.id = any($1)
ORDER BY s.id FOR SHARE OF u, s, c
"#,
    )
    .bind(required)
    .fetch_all(&mut *tx)
    .await?;
    let profiles = rows
        .iter()
        .filter_map(|row| row.profile.as_ref().map(|profile| (row.id, profile)))
        .collect::<BTreeMap<_, _>>();
    let native = rows
        .iter()
        .map(|row| (row.id, (row.user_id, &row.catalog)))
        .collect::<BTreeMap<_, _>>();
    if draft
        .request
        .sources
        .iter()
        .chain(&draft.request.destinations)
        .any(|source| {
            native
                .get(source)
                .is_none_or(|(owner, _)| *owner != user_id)
        })
    {
        return Err(Error::Invalid("select sources in this workspace".into()));
    }
    let identity = |id| native.get(&id).map(|(_, catalog)| catalog.as_str());
    let mut adjacent = BTreeMap::<_, Vec<_>>::new();
    for (index, saved) in policies.iter().enumerate() {
        let policy = &saved.draft;
        if Some(saved.id) != existing {
            for catalog in policy
                .request
                .sources
                .iter()
                .chain(&policy.request.destinations)
                .copied()
                .filter_map(identity)
            {
                adjacent.entry(catalog).or_default().push(index);
            }
        }
    }
    let mut pending = draft
        .request
        .sources
        .iter()
        .chain(&draft.request.destinations)
        .copied()
        .collect::<Vec<_>>();
    let mut connected = std::collections::BTreeSet::new();
    while let Some(id) = pending.pop() {
        if let Some(catalog) = identity(id)
            && let Some(indices) = adjacent.remove(catalog)
        {
            for index in indices {
                if connected.insert(index) {
                    let request = &policies[index].draft.request;
                    pending.extend(&request.sources);
                    pending.extend(&request.destinations);
                }
            }
        }
    }
    let drafts = connected
        .iter()
        .map(|&index| &policies[index].draft)
        .chain(std::iter::once(draft));
    let mut effects = BTreeMap::<_, BTreeMap<Selection, Vec<Selection>>>::new();
    for (id, profile) in &profiles {
        if let Some(key) = identity(*id) {
            let known = effects.entry(key).or_default();
            for (write, affected) in &profile.write_effects {
                known.entry(*write).or_default().extend(&affected.affects);
            }
        }
    }
    const UNKNOWN: &[Selection] = &[
        Selection::Progress,
        Selection::Rating,
        Selection::Status,
        Selection::Dates,
        Selection::Completions,
        Selection::History,
        Selection::Membership,
        Selection::Notes,
    ];
    validate_routes(
        drafts
            .clone()
            .map(|policy| (&policy.request, policy.enabled)),
        identity,
        |key, channel| {
            effects.get(key).map_or(UNKNOWN, |effect| {
                effect.get(&channel).map_or(&[], Vec::as_slice)
            })
        },
    )
    .map_err(|error| Error::Invalid(error.into()))?;
    crate::models::sync::validate_counting(drafts, identity).map_err(Error::Invalid)?;

    Ok(())
}
