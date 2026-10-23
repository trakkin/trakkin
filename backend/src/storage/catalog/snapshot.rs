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
        let items = items(tx, sources).await?;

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
