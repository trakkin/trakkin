use std::collections::BTreeMap;

use sqlx::{FromRow, PgConnection, types::Json};
use uuid::Uuid;

use super::{Error, SyncStore};
use crate::models::{
    catalog::Profile,
    sync::{Policy, PolicyDraft, validate_routes},
};

#[derive(FromRow)]
struct Library {
    id: Uuid,
    catalog: String,
}

impl SyncStore {
    pub async fn policies(&self) -> Result<Vec<Policy>, Error> {
        Ok(sqlx::query_as(
            r#"
SELECT
    id, revision, name, review, interval_minutes, request, next_run_at
FROM sync_policies
ORDER BY LOWER(name), id
"#,
        )
        .fetch_all(&self.0)
        .await?)
    }

    pub async fn policy(&self, id: Uuid) -> Result<Policy, Error> {
        sqlx::query_as(
            r#"
SELECT
    id, revision, name, review, interval_minutes, request, next_run_at
FROM sync_policies
WHERE id = $1
"#,
        )
        .bind(id)
        .fetch_optional(&self.0)
        .await?
        .ok_or(Error::Changed)
    }

    pub async fn save_policy(
        &self,
        existing: Option<(Uuid, i64)>,
        draft: PolicyDraft,
        profiles: &BTreeMap<Uuid, Profile>,
    ) -> Result<Policy, Error> {
        let mut tx = self.0.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(34122)")
            .execute(&mut *tx)
            .await?;
        check_routes(&mut tx, existing.map(|entry| entry.0), &draft).await?;
        crate::models::sync::validate_support(&draft, profiles).map_err(Error::Invalid)?;
        let (id, revision, next_run_at): (Uuid, i64, _) = if let Some((id, revision)) = existing {
            sqlx::query_as(
                r#"
UPDATE sync_policies
SET
    revision = revision + 1,
    name = $3,
    review = $4,
    interval_minutes = $5,
    request = $6,
    next_run_at = current_timestamp + make_interval(mins => $5)
WHERE id = $1 AND revision = $2
RETURNING id, revision, next_run_at
"#,
            )
            .bind(id)
            .bind(revision)
            .bind(&draft.name)
            .bind(draft.review)
            .bind(draft.interval_minutes)
            .bind(Json(&draft.request))
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::Changed)?
        } else {
            sqlx::query_as(
                r#"
INSERT INTO sync_policies (
    id, name, review, interval_minutes, request, next_run_at
)
VALUES (
    $1, $2, $3, $4, $5, current_timestamp + make_interval(mins => $4)
)
RETURNING id, revision, next_run_at
"#,
            )
            .bind(crate::random_uuid()?)
            .bind(&draft.name)
            .bind(draft.review)
            .bind(draft.interval_minutes)
            .bind(Json(&draft.request))
            .fetch_one(&mut *tx)
            .await?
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
    source_id, role, position
)
SELECT
    $1 AS policy_id, source_id, $2 AS role, position
FROM
    UNNEST($3::UUID[]) WITH ORDINALITY AS members (source_id, position)
"#,
            )
            .bind(id)
            .bind(role)
            .bind(sources)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(Policy {
            id,
            revision,
            next_run_at,
            draft,
        })
    }

    pub async fn remove_policy(&self, id: Uuid) -> Result<(), Error> {
        sqlx::query("DELETE FROM sync_policies WHERE id = $1")
            .bind(id)
            .execute(&self.0)
            .await?;
        Ok(())
    }
}

async fn check_routes(
    tx: &mut PgConnection,
    existing: Option<Uuid>,
    draft: &PolicyDraft,
) -> Result<(), Error> {
    let policies: Vec<Policy> = sqlx::query_as(
        "SELECT id, revision, name, review, interval_minutes, request
FROM sync_policies",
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
SELECT s.id, s.catalog
FROM sync_catalogs s
WHERE s.removed_at IS NULL AND s.id = any($1)
ORDER BY s.id FOR SHARE OF s
"#,
    )
    .bind(required)
    .fetch_all(&mut *tx)
    .await?;
    let native = rows
        .iter()
        .map(|row| (row.id, row.catalog.as_str()))
        .collect::<BTreeMap<_, _>>();
    if draft
        .request
        .sources
        .iter()
        .chain(&draft.request.destinations)
        .any(|source| !native.contains_key(source))
    {
        return Err(Error::Invalid("select existing sources".into()));
    }
    let identity = |id| native.get(&id).copied();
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
    validate_routes(drafts.clone().map(|policy| &policy.request), identity)
        .map_err(|error| Error::Invalid(error.into()))?;
    crate::models::sync::validate_counting(drafts, identity).map_err(Error::Invalid)?;

    Ok(())
}
