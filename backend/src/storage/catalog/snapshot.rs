use std::collections::BTreeMap;

use sqlx::{PgConnection, QueryBuilder, types::Json};
use uuid::Uuid;

use super::{CatalogStore, Error};
use crate::models::catalog::{Item, Profile};

pub(crate) struct Snapshot {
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

    pub(crate) async fn capture(&self, sources: &[Uuid]) -> Result<Snapshot, Error> {
        let mut tx = self.0.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await?;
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
        let items = items(&mut tx, sources).await?;
        tx.commit().await?;
        Ok(Snapshot { items, profiles })
    }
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
