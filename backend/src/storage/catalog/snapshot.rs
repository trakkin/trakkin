use sqlx::{PgConnection, QueryBuilder, types::Json};
use uuid::Uuid;

use super::{CatalogStore, Error};
use crate::models::catalog::Item;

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
