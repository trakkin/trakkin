use std::collections::BTreeMap;

use sqlx::{PgConnection, QueryBuilder, types::Json};
use uuid::Uuid;

use super::{CatalogError, CatalogStore};
use crate::models::{
    catalog::{CatalogEvent, Event, IdentifierPrecedence, Item, Profile},
    sync::{ContentEvidence, LibraryRevision},
};

const MAX_SCOPE: usize = 4096;

#[derive(Clone, Copy)]
pub(crate) enum Scope<'a> {
    All,
    Related(&'a [String]),
    Since(&'a ContentEvidence),
}

pub(crate) struct Snapshot {
    pub scope_revision: Option<String>,
    pub basis: Vec<LibraryRevision>,
    pub items: Vec<(Uuid, Item)>,
    pub profiles: BTreeMap<Uuid, Profile>,
    pub precedences: BTreeMap<Uuid, IdentifierPrecedence>,
    pub events: Vec<(Uuid, CatalogEvent)>,
}

impl CatalogStore {
    pub(crate) async fn observe_profile(
        &self,
        target: &super::LibraryTarget,
        profile: &crate::models::catalog::Profile,
    ) -> Result<(), CatalogError> {
        let mut tx = self.pool.begin().await?;
        super::check_target(&mut tx, target).await?;
        sqlx::query(
            r#"
UPDATE catalog_library_updates
SET
    profile = $2,
    profile_fingerprint = $3,
    revision = revision + (profile_fingerprint IS DISTINCT FROM $3)::integer
WHERE library_id = $1 AND profile IS DISTINCT FROM $2
"#,
        )
        .bind(target.id)
        .bind(Json(profile))
        .bind(profile.fingerprint())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub(crate) async fn basis(
        &self,
        user_id: Uuid,
        libraries: &[Uuid],
        inputs: &[Uuid],
    ) -> Result<Vec<LibraryRevision>, CatalogError> {
        let basis = revisions(
            &mut *self.pool.acquire().await?,
            user_id,
            libraries,
            inputs,
            false,
        )
        .await?;
        if basis.len() != libraries.len() {
            return Err(CatalogError::Unavailable);
        }
        Ok(basis)
    }

    pub(crate) async fn capture(
        &self,
        user_id: Uuid,
        libraries: &[Uuid],
        inputs: &[Uuid],
        history: bool,
        scope: Scope<'_>,
    ) -> Result<Snapshot, CatalogError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await?;
        let snapshot = Snapshot::read(&mut tx, user_id, libraries, inputs, history, scope).await?;
        tx.commit().await?;
        Ok(snapshot)
    }
}

impl Snapshot {
    pub(crate) async fn read(
        tx: &mut PgConnection,
        user_id: Uuid,
        libraries: &[Uuid],
        inputs: &[Uuid],
        history: bool,
        selection: Scope<'_>,
    ) -> Result<Self, CatalogError> {
        let basis = revisions(tx, user_id, libraries, inputs, false).await?;
        if basis.len() != libraries.len() {
            return Err(CatalogError::Unavailable);
        }
        let profiles: BTreeMap<_, _> = sqlx::query_as::<_, (Uuid, Json<Profile>)>(
            r#"
SELECT library_id, profile FROM catalog_library_updates
WHERE library_id = any($1) AND profile IS NOT NULL
"#,
        )
        .bind(libraries)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|(id, Json(profile))| (id, profile))
        .collect();
        let precedences = sqlx::query_as::<_, (Uuid, Vec<String>, Vec<String>)>(
            r#"
SELECT id, preferred_identifiers, ignored_identifiers
FROM libraries
WHERE id = any($1)
"#,
        )
        .bind(libraries)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|(id, preferred, ignored)| {
            let ignored = ignored.into_iter().collect();
            (id, IdentifierPrecedence { preferred, ignored })
        })
        .collect();
        let (scope_revision, scope) = if history {
            None
        } else {
            selection.resolve(tx, libraries, &basis).await?
        }
        .unzip();
        let mut items = items(tx, libraries, scope.as_deref()).await?;
        restore_origins(tx, inputs, &mut items, scope.is_some()).await?;
        let events = if history {
            history_snapshot(tx, libraries, Some(inputs)).await?
        } else if profiles
            .iter()
            .any(|(id, p)| !inputs.contains(id) && p.first_watch_only)
        {
            history_snapshot(tx, inputs, None).await?
        } else {
            Vec::new()
        };
        Ok(Snapshot {
            scope_revision,
            profiles,
            precedences,
            basis,
            items,
            events,
        })
    }
}

pub(crate) async fn revisions(
    tx: &mut PgConnection,
    user_id: Uuid,
    libraries: &[Uuid],
    inputs: &[Uuid],
    lock: bool,
) -> Result<Vec<LibraryRevision>, sqlx::Error> {
    if lock {
        sqlx::query(
            r#"
SELECT s.id
FROM libraries s
JOIN accounts a ON a.id = s.account_id
JOIN connections c ON c.id = s.connection_id
JOIN providers p ON p.provider_id = c.provider_id
JOIN catalog_library_updates u ON u.library_id = s.id
WHERE s.id = ANY($1)
ORDER BY s.id
FOR SHARE OF s, a, c, u
FOR KEY SHARE OF p
"#,
        )
        .bind(libraries)
        .fetch_all(&mut *tx)
        .await?;
    }
    sqlx::query_as(
        r#"
SELECT
    s.id,
    encode(sha256(convert_to(jsonb_build_array(
        c.provider_id, c.id, c.execution_revision,
        p.artifact_id, a.id, a.provider_key_namespace,
        a.provider_key_value, s.provider_key_namespace, s.provider_key_value,
        s.kind_namespace, s.kind_name,
        s.preferred_identifiers, s.ignored_identifiers
    )::text, 'UTF8')), 'hex') AS identity,
    u.addresses,
    u.profile_fingerprint AS profile,
    u.restore_pending,
    exists(
        SELECT 1 FROM (
            SELECT status FROM catalog_scans
            WHERE library_id = s.id AND s.id = any($3) AND status <> 'queued'
            ORDER BY revision DESC LIMIT 1
        ) scan WHERE status IN ('running', 'partial', 'failed')
    ) AS incomplete,
    u.revision AS observations
FROM libraries s
JOIN accounts a ON a.id = s.account_id
JOIN connections c ON c.id = s.connection_id
JOIN providers p ON p.provider_id = c.provider_id
JOIN catalog_library_updates u ON u.library_id = s.id
WHERE
    c.user_id = $1 AND s.id = any($2)
    AND s.included AND s.availability = 'available'
    AND c.status = 'ready'
    AND a.removed_at IS NULL AND s.removed_at IS NULL
ORDER BY s.id
"#,
    )
    .bind(user_id)
    .bind(libraries)
    .bind(inputs)
    .fetch_all(tx)
    .await
}

impl Scope<'_> {
    async fn resolve(
        self,
        tx: &mut PgConnection,
        libraries: &[Uuid],
        basis: &[LibraryRevision],
    ) -> Result<Option<(String, Vec<String>)>, CatalogError> {
        if matches!(self, Self::All) {
            return Ok(None);
        }
        let revision: String = sqlx::query_scalar("SELECT revision FROM mapping_evaluation")
            .fetch_one(&mut *tx)
            .await?;
        let roots = match self {
            Self::Related(seeds) => related_roots(tx, libraries, seeds).await?,
            Self::Since(previous) if previous.mapping_revision == revision => {
                changes_since(tx, libraries, previous, basis).await?
            }
            _ => None,
        };
        Ok(roots.map(|roots| (revision, roots)))
    }
}

async fn changes_since(
    tx: &mut PgConnection,
    libraries: &[Uuid],
    previous: &ContentEvidence,
    basis: &[LibraryRevision],
) -> Result<Option<Vec<String>>, CatalogError> {
    if previous.basis.len() != basis.len()
        || previous.basis.iter().zip(basis).any(|(then, now)| {
            !now.compatible(then)
                || now.incomplete
                || now.addresses != then.addresses
                || now.observations < then.observations
        })
    {
        return Ok(None);
    }
    let (ids, revisions): (Vec<_>, Vec<_>) = previous
        .basis
        .iter()
        .map(|row| (row.id, row.observations))
        .unzip();
    let changes: Vec<Vec<String>> = sqlx::query_scalar(
        r#"
SELECT item.address_roots
FROM unnest($1::uuid[], $2::bigint[]) AS prior (library_id, revision)
JOIN catalog_items item ON item.library_id = prior.library_id
WHERE item.removed_at IS NULL AND item.changed_revision > prior.revision
LIMIT $3
"#,
    )
    .bind(ids)
    .bind(revisions)
    .bind((MAX_SCOPE + 1) as i64)
    .fetch_all(&mut *tx)
    .await?;
    if changes.len() > MAX_SCOPE || changes.iter().any(Vec::is_empty) {
        return Ok(None);
    }
    let mut seeds = changes.into_iter().flatten().collect::<Vec<_>>();
    seeds.sort_unstable();
    seeds.dedup();
    related_roots(tx, libraries, &seeds).await
}

async fn related_roots(
    tx: &mut PgConnection,
    libraries: &[Uuid],
    seeds: &[String],
) -> Result<Option<Vec<String>>, CatalogError> {
    if seeds.is_empty() || seeds.len() > MAX_SCOPE {
        return Ok(None);
    }
    let roots: Vec<String> = sqlx::query_scalar(
        r#"
WITH RECURSIVE connected (reference) AS (
    SELECT unnest($1::text[]) AS reference
    UNION
    SELECT neighbor.reference
    FROM connected root
    CROSS JOIN LATERAL (
        SELECT unnest(i.address_roots) AS reference
        FROM catalog_items i
        WHERE
            i.library_id = any($2) AND i.removed_at IS NULL
            AND i.address_roots @> ARRAY[root.reference]
        UNION ALL
        SELECT unnest(c.roots) AS reference
        FROM mapping_candidates c
        WHERE c.enabled AND mapping_has_root(c.roots, root.reference)
    ) neighbor
)

SELECT reference FROM connected LIMIT $3
"#,
    )
    .bind(seeds)
    .bind(libraries)
    .bind((MAX_SCOPE + 1) as i64)
    .fetch_all(tx)
    .await?;
    Ok((roots.len() <= MAX_SCOPE).then_some(roots))
}

pub(super) async fn items(
    tx: &mut PgConnection,
    libraries: &[Uuid],
    scope: Option<&[String]>,
) -> Result<Vec<(Uuid, Item)>, CatalogError> {
    let mut query = QueryBuilder::new(
        "SELECT library_id, document FROM catalog_items WHERE removed_at IS NULL AND library_id = any(",
    );
    query.push_bind(libraries).push(")");
    if let Some(roots) = scope {
        query.push(" AND address_roots && ").push_bind(roots);
    }
    query.push(r#" ORDER BY library_id, item_key COLLATE "C""#);
    let rows: Vec<(Uuid, Json<Item>)> = query.build_query_as().fetch_all(tx).await?;
    Ok(rows
        .into_iter()
        .map(|(library_id, Json(item))| (library_id, item))
        .collect())
}

async fn restore_origins(
    tx: &mut PgConnection,
    inputs: &[Uuid],
    items: &mut [(Uuid, Item)],
    scoped: bool,
) -> Result<(), CatalogError> {
    use crate::models::{catalog::Field, sync::ProposedWrite};
    let mut query = QueryBuilder::new(
        r#"
SELECT o.library_id, o.item_key, o.field_key, w.document
FROM catalog_field_origins o JOIN sync_writes w ON w.id = o.write_id
WHERE w.outcome = 'changed' AND o.library_id = any(
"#,
    );
    query.push_bind(inputs).push(")");
    if scoped {
        let (ids, keys): (Vec<_>, Vec<_>) = items
            .iter()
            .filter(|(id, _)| inputs.contains(id))
            .map(|(id, item)| (*id, item.key.as_str()))
            .unzip();
        query
            .push(" AND (o.library_id, o.item_key) IN (SELECT * FROM unnest(")
            .push_bind(ids)
            .push("::uuid[], ")
            .push_bind(keys)
            .push("::text[]))");
    }
    let proofs: Vec<(Uuid, String, Json<Field>, Json<ProposedWrite>)> =
        query.build_query_as().fetch_all(tx).await?;
    for (library_id, key, Json(field), Json(write)) in proofs {
        let Ok(index) =
            items.binary_search_by(|(id, item)| (id, &item.key).cmp(&(&library_id, &key)))
        else {
            continue;
        };
        let item = &mut items[index].1;
        if item.interpretation() != write.interpretation
            || !write.fields.iter().any(|v| {
                v.field == field
                    && item.state.as_ref().and_then(|state| state.value(&field)) == Some(&v.value)
            })
        {
            continue;
        }
        let mut origins = write
            .contributors
            .into_iter()
            .filter(|c| c.destination_field.as_ref() == Some(&field));
        if let Some(origin) = origins.next()
            && origins.next().is_none()
            && origin
                .observation
                .as_ref()
                .is_some_and(|v| v.field == field)
        {
            item.upstream.insert(field, origin);
        }
    }
    Ok(())
}

async fn history_snapshot(
    tx: &mut PgConnection,
    libraries: &[Uuid],
    inputs: Option<&[Uuid]>,
) -> Result<Vec<(Uuid, CatalogEvent)>, CatalogError> {
    let rows: Vec<(Uuid, Uuid, Json<Event>)> = if let Some(inputs) = inputs {
        sqlx::query_as(
            r#"
SELECT library_id, id, document
FROM catalog_events
WHERE
    library_id = any($1) AND kind = 'completed' AND NOT deleted
    AND (library_id = any($2) OR id IN (SELECT id FROM unattributed_events))
ORDER BY occurred_at, library_id, event_key
"#,
        )
        .bind(libraries)
        .bind(inputs)
        .fetch_all(tx)
        .await?
    } else {
        sqlx::query_as(
            r#"
SELECT DISTINCT ON (library_id, item_key) library_id, id, document
FROM catalog_events
WHERE
    library_id = ANY($1) AND item_key IS NOT NULL AND kind = 'completed'
    AND NOT deleted AND document #>> '{time,kind}' = 'instant'
ORDER BY library_id, item_key, occurred_at, event_key
"#,
        )
        .bind(libraries)
        .fetch_all(tx)
        .await?
    };
    Ok(rows
        .into_iter()
        .map(|(library_id, id, Json(event))| (library_id, CatalogEvent { id, event }))
        .collect())
}

#[cfg(all(test, feature = "embedded-database"))]
mod tests {
    use super::*;
    use crate::{
        models::mappings::SaveMappingRequest, storage::mappings::MappingStore,
        testing::TestDatabase,
    };

    #[tokio::test]
    async fn scoped_replay_follows_mapping_chains_aliases_and_denials() {
        let database = TestDatabase::create().await;
        let pool = &database.pool;
        let mappings = MappingStore::open(pool.clone(), database.path())
            .await
            .unwrap();
        mappings
            .save(SaveMappingRequest {
                expected_fingerprint: mappings.state().await.unwrap().fingerprint,
                record: "a://1 <=> b://2\n\n# Different works\nc://3 !<=> d://4".into(),
                replaces: None,
            })
            .await
            .unwrap();
        let mut tx = pool.begin().await.unwrap();
        sqlx::query(
            r#"
CREATE TEMP TABLE catalog_items (
    library_id UUID, address_roots TEXT[], removed_at TIMESTAMPTZ
) ON COMMIT DROP
"#,
        )
        .execute(&mut *tx)
        .await
        .unwrap();
        let library_id = Uuid::new_v4();
        sqlx::query(
            r#"
INSERT INTO catalog_items (library_id, address_roots, removed_at) VALUES
($1, ARRAY['b://2', 'c://3'], NULL),
($1, ARRAY['c://3', 'gone://5'], current_timestamp),
($2, ARRAY['a://1', 'foreign://6'], NULL),
($1, ARRAY['unrelated://7'], NULL)
"#,
        )
        .bind(library_id)
        .bind(Uuid::new_v4())
        .execute(&mut *tx)
        .await
        .unwrap();
        let mut roots = related_roots(&mut tx, &[library_id], &["a://1".into()])
            .await
            .unwrap()
            .unwrap();
        roots.sort();
        assert_eq!(roots, ["a://1", "b://2", "c://3", "d://4"]);
        assert!(
            related_roots(&mut tx, &[library_id], &[])
                .await
                .unwrap()
                .is_none()
        );
        tx.rollback().await.unwrap();
    }
}
