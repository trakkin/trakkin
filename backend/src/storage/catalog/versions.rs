use serde::Serialize;
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{CatalogStore, Error};
use crate::models::catalog::Item;

#[derive(Debug, FromRow, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The observed library revision after a scan or before a run or provider change."
)]
pub struct Checkpoint {
    pub id: Uuid,
    pub revision: i64,
    pub captured_at: i64,
    pub provider_version: Option<String>,
    pub complete: bool,
    pub scan_id: Option<Uuid>,
    pub run_id: Option<Uuid>,
}

#[derive(Debug, FromRow)]
pub struct Version {
    pub valid_from: i64,
    pub valid_until: Option<i64>,
    pub observed_at: i64,
    pub provider_version: Option<String>,
    pub write_id: Option<Uuid>,
    pub scan_id: Option<Uuid>,
    pub retired: bool,
    #[sqlx(json)]
    pub document: Item,
}

impl CatalogStore {
    pub async fn checkpoints(
        &self,
        user: Uuid,
        source: Uuid,
        before: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<Checkpoint>, Error> {
        Ok(sqlx::query_as(
            r#"
SELECT
    h.id,
    h.revision,
    (extract(EPOCH FROM h.captured_at) * 1000)::bigint AS captured_at,
    p.version AS provider_version, h.complete, h.scan_id, h.run_id
FROM catalog_checkpoints h
JOIN sources s ON s.id = h.source_id
JOIN connections c ON c.id = s.connection_id
LEFT JOIN provider_installations p ON p.artifact_id = h.artifact_id
WHERE
    c.user_id = $1 AND s.id = $2
    AND ($3::uuid IS NULL OR (h.captured_at, h.id) < (
        SELECT captured_at, id
        FROM catalog_checkpoints
        WHERE id = $3 AND source_id = $2
    ))
ORDER BY h.captured_at DESC, h.id DESC LIMIT $4
"#,
        )
        .bind(user)
        .bind(source)
        .bind(before)
        .bind(limit)
        .fetch_all(&self.0)
        .await?)
    }

    pub async fn versions(
        &self,
        user: Uuid,
        source: Uuid,
        key: &str,
        before: Option<i64>,
        limit: i64,
    ) -> Result<Vec<Version>, Error> {
        Ok(sqlx::query_as(
            r#"
SELECT * FROM catalog_versions
WHERE
    user_id = $1 AND source_id = $2 AND item_key = $3
    AND ($4::bigint IS NULL OR valid_from < $4)
ORDER BY valid_from DESC LIMIT $5
"#,
        )
        .bind(user)
        .bind(source)
        .bind(key)
        .bind(before)
        .bind(limit)
        .fetch_all(&self.0)
        .await?)
    }

    pub async fn retained_entries(
        &self,
        user: Uuid,
        source: Uuid,
        search: &str,
        after: &str,
        limit: i64,
    ) -> Result<Vec<Version>, Error> {
        Ok(sqlx::query_as(
            r#"
SELECT * FROM (
    SELECT DISTINCT ON (v.item_key) v.*
    FROM catalog_versions v
    JOIN catalog_items i USING (source_id, item_key)
    WHERE
        v.user_id = $1 AND v.source_id = $2 AND v.item_key > $3
        AND v.document #>> '{state,tracked}' = 'true'
        AND (
            NOT v.available OR i.removed_at IS NOT NULL
            OR i.document #>> '{state,tracked}' = 'false'
        )
    ORDER BY v.item_key, v.valid_from DESC
) latest
WHERE strpos(lower(document ->> 'title'), lower($4)) > 0
ORDER BY item_key LIMIT $5
"#,
        )
        .bind(user)
        .bind(source)
        .bind(after)
        .bind(search)
        .bind(limit)
        .fetch_all(&self.0)
        .await?)
    }

    pub async fn prune_history(&self, days: i32) -> Result<(), Error> {
        let mut tx = self.0.begin().await?;
        sqlx::query(
            r#"
DELETE FROM catalog_checkpoints WHERE id IN (
    SELECT id FROM catalog_checkpoints WHERE
        captured_at < current_timestamp - make_interval(days => $1)
    ORDER BY captured_at LIMIT 5000
)
"#,
        )
        .bind(days)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            r#"
DELETE FROM catalog_item_versions WHERE (source_id, item_key, valid_from) IN (
    SELECT v.source_id, v.item_key, v.valid_from FROM catalog_item_versions v
    WHERE
        v.superseded_at < current_timestamp - make_interval(days => $1)
        AND NOT EXISTS (
            SELECT
                1 FROM catalog_checkpoints c WHERE
                c.source_id = v.source_id
                AND c.revision >= v.valid_from AND c.revision < v.valid_until
        )
        AND NOT EXISTS (
            SELECT 1 FROM sync_writes w JOIN sync_runs r ON r.id = w.run_id
            WHERE
                w.source_id = v.source_id
                AND w.item_key = v.item_key
                AND w.before_revision <= v.valid_from
                AND (
                    r.status IN ('applying', 'awaiting_review')
                    OR r.created_at
                    >= current_timestamp - make_interval(days => $1)
                )
        )
    ORDER BY v.superseded_at LIMIT 5000
)
"#,
        )
        .bind(days)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
