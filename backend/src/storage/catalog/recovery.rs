use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{CatalogError, CatalogStore};
use crate::models::catalog::Item;

#[derive(Debug, FromRow, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The observed library revision after a scan or before a run or provider change. Only complete checkpoints allow library restore."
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

#[derive(FromRow)]
pub(crate) struct CheckpointChange {
    #[sqlx(json)]
    pub saved: Item,
    #[sqlx(flatten)]
    pub current: Version,
}

#[derive(FromRow)]
pub(crate) struct CheckpointCounts {
    pub unchanged: i64,
    pub unknown: i64,
}

impl CatalogStore {
    pub async fn checkpoints(
        &self,
        user: Uuid,
        library_id: Uuid,
        before: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<Checkpoint>, CatalogError> {
        Ok(sqlx::query_as(
            r#"
SELECT
    h.id,
    h.revision,
    (extract(EPOCH FROM h.captured_at) * 1000)::bigint AS captured_at,
    p.version AS provider_version, h.complete, h.scan_id, h.run_id
FROM catalog_checkpoints h
JOIN libraries s ON s.id = h.library_id
JOIN connections c ON c.id = s.connection_id
LEFT JOIN provider_installations p ON p.artifact_id = h.artifact_id
WHERE
    c.user_id = $1 AND s.id = $2
    AND ($3::uuid IS NULL OR (h.captured_at, h.id) < (
        SELECT captured_at, id
        FROM catalog_checkpoints
        WHERE id = $3 AND library_id = $2
    ))
ORDER BY h.captured_at DESC, h.id DESC LIMIT $4
"#,
        )
        .bind(user)
        .bind(library_id)
        .bind(before)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn checkpoint_revision(
        &self,
        user: Uuid,
        library_id: Uuid,
        checkpoint: Uuid,
    ) -> Result<i64, CatalogError> {
        sqlx::query_scalar(
            r#"
SELECT h.revision FROM catalog_checkpoints h
JOIN libraries s ON s.id = h.library_id
JOIN connections c ON c.id = s.connection_id
WHERE
    c.user_id = $1
    AND s.id = $2
    AND h.id = $3
    AND h.complete
"#,
        )
        .bind(user)
        .bind(library_id)
        .bind(checkpoint)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| CatalogError::Invalid("The checkpoint is incomplete or unavailable".into()))
    }

    pub async fn versions(
        &self,
        user: Uuid,
        library_id: Uuid,
        key: &str,
        before: Option<i64>,
        limit: i64,
    ) -> Result<Vec<Version>, CatalogError> {
        Ok(sqlx::query_as(
            r#"
SELECT * FROM catalog_versions
WHERE
    user_id = $1 AND library_id = $2 AND item_key = $3
    AND ($4::bigint IS NULL OR valid_from < $4)
ORDER BY valid_from DESC LIMIT $5
"#,
        )
        .bind(user)
        .bind(library_id)
        .bind(key)
        .bind(before)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn retained_entries(
        &self,
        user: Uuid,
        library_id: Uuid,
        search: &str,
        after: &str,
        limit: i64,
    ) -> Result<Vec<Version>, CatalogError> {
        Ok(sqlx::query_as(
            r#"
SELECT * FROM (
    SELECT DISTINCT ON (v.item_key) v.*
    FROM catalog_versions v
    JOIN catalog_items i USING (library_id, item_key)
    WHERE
        v.user_id = $1 AND v.library_id = $2 AND v.item_key > $3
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
        .bind(library_id)
        .bind(after)
        .bind(search)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn checkpoint_counts(
        &self,
        user: Uuid,
        library_id: Uuid,
        revision: i64,
    ) -> Result<CheckpointCounts, CatalogError> {
        Ok(sqlx::query_as(
            r#"
SELECT
    count(*) FILTER (WHERE i.valid_from <= $3) AS unchanged,
    count(*) FILTER (
        WHERE i.valid_from > $3
        AND i.document #>> '{state,tracked}' = 'true'
        AND NOT EXISTS (
            SELECT 1 FROM catalog_item_versions v
            WHERE
                v.library_id = i.library_id AND v.item_key = i.item_key
                AND v.valid_from <= $3 AND v.valid_until > $3
                AND v.removed_at IS NULL
                AND v.document #>> '{state,tracked}' IS NOT NULL
        )
    ) AS unknown
FROM catalog_items i
JOIN libraries s ON s.id = i.library_id
JOIN connections c ON c.id = s.connection_id
WHERE
    c.user_id = $1
    AND s.id = $2
    AND i.removed_at IS NULL
"#,
        )
        .bind(user)
        .bind(library_id)
        .bind(revision)
        .fetch_one(&self.pool)
        .await?)
    }

    pub(crate) async fn item_change(
        &self,
        user: Uuid,
        library_id: Uuid,
        key: &str,
        revision: i64,
    ) -> Result<CheckpointChange, CatalogError> {
        sqlx::query_as(
            r#"
SELECT live.*, saved.document AS saved
FROM catalog_versions saved
JOIN catalog_versions live USING (library_id, item_key)
WHERE
    live.user_id = $1 AND live.library_id = $2 AND live.valid_until IS NULL
    AND saved.item_key = $3 AND saved.valid_from = $4 AND NOT saved.retired
"#,
        )
        .bind(user)
        .bind(library_id)
        .bind(key)
        .bind(revision)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| CatalogError::Invalid("This version is unavailable or expired.".into()))
    }

    pub(crate) async fn checkpoint_changes(
        &self,
        user: Uuid,
        library_id: Uuid,
        revision: i64,
        after: &str,
        limit: i64,
    ) -> Result<Vec<CheckpointChange>, CatalogError> {
        Ok(sqlx::query_as(
            r#"
SELECT live.*, saved.document AS saved
FROM catalog_item_versions saved
JOIN catalog_versions live USING (library_id, item_key)
WHERE
    live.user_id = $1 AND live.library_id = $2 AND live.valid_until IS NULL
    AND saved.item_key > $3
    AND saved.valid_from <= $4
    AND saved.valid_until > $4
    AND saved.removed_at IS NULL
ORDER BY saved.item_key LIMIT $5
"#,
        )
        .bind(user)
        .bind(library_id)
        .bind(after)
        .bind(revision)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    pub(crate) async fn versions_since(
        &self,
        user: Uuid,
        library_id: Uuid,
        starts: &BTreeMap<&str, i64>,
    ) -> Result<BTreeMap<String, Vec<Version>>, CatalogError> {
        let rows: Vec<Version> = sqlx::query_as(
            r#"
SELECT v.* FROM catalog_versions v
JOIN unnest($3::text[], $4::bigint[]) AS requested (item_key, revision)
    ON v.item_key = requested.item_key AND v.valid_from >= requested.revision
WHERE v.user_id = $1 AND v.library_id = $2
ORDER BY v.item_key, v.valid_from
"#,
        )
        .bind(user)
        .bind(library_id)
        .bind(starts.keys().copied().collect::<Vec<_>>())
        .bind(starts.values().copied().collect::<Vec<_>>())
        .fetch_all(&self.pool)
        .await?;
        let mut versions = BTreeMap::<_, Vec<_>>::new();
        for row in rows {
            versions
                .entry(row.document.key.clone())
                .or_default()
                .push(row);
        }
        Ok(versions)
    }

    /// Like `versions_since`, but starts with the version that was current at each revision.
    pub(crate) async fn versions_from(
        &self,
        user: Uuid,
        library_id: Uuid,
        starts: &BTreeMap<&str, i64>,
    ) -> Result<BTreeMap<String, Vec<Version>>, CatalogError> {
        let mut current = BTreeMap::new();
        for (key, start) in starts {
            let revision: Option<i64> = sqlx::query_scalar(
                r#"
SELECT max(valid_from) FROM catalog_versions
WHERE user_id = $1 AND library_id = $2 AND item_key = $3 AND valid_from <= $4
"#,
            )
            .bind(user)
            .bind(library_id)
            .bind(key)
            .bind(start)
            .fetch_one(&self.pool)
            .await?;
            current.insert(*key, revision.unwrap_or(*start));
        }
        self.versions_since(user, library_id, &current).await
    }

    /// Finds titles with finished episodes that the given run didn't write.
    pub(crate) async fn watched_outside(
        &self,
        library_id: Uuid,
        run: Uuid,
        titles: &[&str],
    ) -> Result<BTreeSet<String>, CatalogError> {
        Ok(sqlx::query_scalar::<_, String>(
            r#"
SELECT DISTINCT i.parent_key
FROM catalog_items i
WHERE
    i.library_id = $1 AND i.parent_key = any($3)
    AND i.completed AND i.removed_at IS NULL
    AND NOT EXISTS (
        SELECT 1 FROM sync_writes w
        WHERE
            w.run_id = $2 AND w.library_id = i.library_id
            AND w.item_key = i.item_key
    )
"#,
        )
        .bind(library_id)
        .bind(run)
        .bind(titles)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect())
    }

    pub async fn prune_history(&self, days: i32) -> Result<(), CatalogError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            r#"
DELETE FROM catalog_checkpoints WHERE id IN (
    SELECT id FROM catalog_checkpoints WHERE
        captured_at < current_timestamp - make_interval(days => $1)
        AND NOT EXISTS (
            SELECT 1
            FROM sync_runs
            WHERE trigger = 'recovery' AND status IN ('queued', 'planning')
        )
    ORDER BY captured_at LIMIT 5000
)
"#,
        )
        .bind(days)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            r#"
DELETE FROM catalog_item_versions WHERE (library_id, item_key, valid_from) IN (
    SELECT v.library_id, v.item_key, v.valid_from FROM catalog_item_versions v
    WHERE
        v.superseded_at < current_timestamp - make_interval(days => $1)
        AND NOT EXISTS (
            SELECT
                1 FROM catalog_checkpoints c WHERE
                c.library_id = v.library_id
                AND c.revision >= v.valid_from AND c.revision < v.valid_until
        )
        AND NOT EXISTS (
            SELECT 1 FROM sync_writes w JOIN sync_runs r ON r.id = w.run_id
            WHERE
                w.library_id = v.library_id
                AND w.item_key = v.item_key
                AND w.before_revision <= v.valid_from
                AND (
                    r.status IN ('applying', 'awaiting_review')
                    OR r.created_at
                    >= current_timestamp - make_interval(days => $1)
                )
        )
        AND NOT EXISTS (
            SELECT 1
            FROM sync_runs
            WHERE trigger = 'recovery' AND status IN ('queued', 'planning')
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
