use std::collections::BTreeMap;

use sqlx::{PgConnection, QueryBuilder, types::Json};
use uuid::Uuid;

use super::{CatalogStore, Error};
use crate::models::{
    catalog::{Item, Profile},
    sync::LibraryRevision,
};

pub(crate) struct Snapshot {
    pub basis: Vec<LibraryRevision>,
    pub items: Vec<(Uuid, Item)>,
    pub profiles: BTreeMap<Uuid, Profile>,
}

impl CatalogStore {
    pub(crate) async fn observe_profile(
        &self,
        target: &super::SourceTarget,
        profile: &crate::models::catalog::Profile,
    ) -> Result<(), Error> {
        let mut tx = self.0.begin().await?;
        super::check_target(&mut tx, target).await?;
        sqlx::query(
            r#"
UPDATE catalog_source_updates
SET
    profile = $2,
    profile_fingerprint = $3,
    revision = revision + (profile_fingerprint IS DISTINCT FROM $3)::integer
WHERE source_id = $1 AND profile IS DISTINCT FROM $2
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

    pub(crate) async fn capture(
        &self,
        user_id: Uuid,
        sources: &[Uuid],
        inputs: &[Uuid],
    ) -> Result<Snapshot, Error> {
        let mut tx = self.0.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await?;
        let snapshot = Snapshot::read(&mut tx, user_id, sources, inputs).await?;
        tx.commit().await?;
        Ok(snapshot)
    }
}

impl Snapshot {
    async fn read(
        tx: &mut PgConnection,
        user_id: Uuid,
        sources: &[Uuid],
        inputs: &[Uuid],
    ) -> Result<Self, Error> {
        let basis = revisions(tx, user_id, sources, inputs, false).await?;
        if basis.len() != sources.len() {
            return Err(Error::Unavailable);
        }
        let profiles = sqlx::query_as::<_, (Uuid, Json<Profile>)>(
            r#"
SELECT source_id, profile FROM catalog_source_updates
WHERE source_id = any($1) AND profile IS NOT NULL
"#,
        )
        .bind(sources)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|(id, Json(profile))| (id, profile))
        .collect();
        let mut items = items(tx, sources).await?;
        restore_origins(tx, inputs, &mut items).await?;

        Ok(Snapshot {
            profiles,
            basis,
            items,
        })
    }
}

pub(crate) async fn revisions(
    tx: &mut PgConnection,
    user_id: Uuid,
    sources: &[Uuid],
    inputs: &[Uuid],
    lock: bool,
) -> Result<Vec<LibraryRevision>, sqlx::Error> {
    if lock {
        sqlx::query(
            r#"
SELECT s.id
FROM sources s
JOIN accounts a ON a.id = s.account_id
JOIN connections c ON c.id = s.connection_id
JOIN provider_deployments d ON d.provider_id = c.provider_id
JOIN catalog_source_updates u ON u.source_id = s.id
WHERE s.id = ANY($1)
ORDER BY s.id
FOR SHARE OF s, a, c, d, u
"#,
        )
        .bind(sources)
        .fetch_all(&mut *tx)
        .await?;
    }
    sqlx::query_as(
        r#"
SELECT
    s.id,
    encode(sha256(convert_to(jsonb_build_array(
        c.provider_id, c.id, c.execution_revision,
        d.artifact_id, d.generation, a.id, a.provider_key_namespace,
        a.provider_key_value, s.provider_key_namespace, s.provider_key_value,
        s.kind_namespace, s.kind_name
    )::text, 'UTF8')), 'hex') AS identity,
    u.profile_fingerprint AS profile,
    exists(
        SELECT 1 FROM (
            SELECT status FROM catalog_scans
            WHERE source_id = s.id AND s.id = any($3) AND status <> 'queued'
            ORDER BY revision DESC LIMIT 1
        ) scan WHERE status IN ('running', 'partial', 'failed')
    ) AS incomplete,
    u.revision AS observations
FROM sources s
JOIN accounts a ON a.id = s.account_id
JOIN connections c ON c.id = s.connection_id
JOIN provider_deployments d ON d.provider_id = c.provider_id
JOIN catalog_source_updates u ON u.source_id = s.id
WHERE
    c.user_id = $1 AND s.id = any($2)
    AND s.included AND s.availability = 'available'
    AND c.status = 'ready'
    AND a.removed_at IS NULL AND s.removed_at IS NULL
ORDER BY s.id
"#,
    )
    .bind(user_id)
    .bind(sources)
    .bind(inputs)
    .fetch_all(tx)
    .await
}

pub(super) async fn items(
    tx: &mut PgConnection,
    sources: &[Uuid],
) -> Result<Vec<(Uuid, Item)>, Error> {
    let mut query = QueryBuilder::new(
        "SELECT source_id, document FROM catalog_items WHERE removed_at IS NULL AND source_id = any(",
    );
    query.push_bind(sources).push(")");
    query.push(r#" ORDER BY source_id, item_key COLLATE "C""#);
    let rows: Vec<(Uuid, Json<Item>)> = query.build_query_as().fetch_all(tx).await?;
    Ok(rows
        .into_iter()
        .map(|(source, Json(item))| (source, item))
        .collect())
}

async fn restore_origins(
    tx: &mut PgConnection,
    inputs: &[Uuid],
    items: &mut [(Uuid, Item)],
) -> Result<(), Error> {
    use crate::models::{catalog::Field, sync::ProposedWrite};
    let mut query = QueryBuilder::new(
        "SELECT o.source_id, o.item_key, o.field_key, w.document
         FROM catalog_field_origins o JOIN sync_writes w ON w.id = o.write_id
         WHERE w.outcome = 'changed' AND o.source_id = any(",
    );
    query.push_bind(inputs).push(")");
    let proofs: Vec<(Uuid, String, Json<Field>, Json<ProposedWrite>)> =
        query.build_query_as().fetch_all(tx).await?;
    for (source, key, Json(field), Json(write)) in proofs {
        let Ok(index) = items.binary_search_by(|(id, item)| (id, &item.key).cmp(&(&source, &key)))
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
