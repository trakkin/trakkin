use sqlx::{FromRow, types::Json};
use uuid::Uuid;

use super::{
    Error, SyncStore,
    locks::{field_key, save_lock},
};
use crate::models::{
    catalog::{Field, Item},
    sync::{Lock, LockMode},
};

#[derive(FromRow)]
pub(crate) struct Removal {
    pub source_revision: i64,
    pub revision: i64,
    #[sqlx(json)]
    pub source: Item,
    #[sqlx(json)]
    pub destination: Item,
    #[sqlx(json)]
    pub previous: Item,
}

impl SyncStore {
    pub(crate) async fn removals(
        &self,
        policy: Uuid,
        source: Uuid,
        destination: Uuid,
    ) -> Result<Vec<Removal>, Error> {
        Ok(sqlx::query_as(
            r#"
SELECT
    i.valid_from AS source_revision,
    i.document AS source,
    prior.document AS previous,
    d.document AS destination, d.valid_from AS revision
FROM sync_policy_sources p
JOIN catalog_items i ON i.source_id = p.source_id
JOIN catalog_item_versions prior
    ON
        prior.source_id = i.source_id AND prior.item_key = i.item_key
        AND prior.valid_until = i.valid_from
JOIN
    sync_policy_sources target
    ON target.policy_id = p.policy_id AND target.source_id = $3
JOIN
    catalog_items d
    ON d.source_id = target.source_id AND d.item_references && i.item_references
JOIN sync_catalogs dest ON dest.id = d.source_id
WHERE
    p.policy_id = $1 AND p.source_id = $2 AND i.valid_from > p.removal_baseline
    AND i.removed_at IS NULL
    AND NOT i.tracked
    AND i.document #>> '{state,tracked}' = 'false'
    AND prior.removed_at IS NULL
    AND prior.document #>> '{state,tracked}' = 'true'
    AND prior.version_artifact = i.version_artifact AND d.removed_at IS NULL
    AND (d.valid_from <= target.removal_baseline OR NOT d.tracked OR EXISTS (
        SELECT 1 FROM sync_writes w JOIN sync_runs r ON r.id = w.run_id
        WHERE
            w.id = d.version_write
            AND w.outcome = 'changed'
            AND r.policy_id = p.policy_id
    ))
    AND NOT EXISTS (
        SELECT
            1 FROM catalog_items x WHERE
            x.source_id = ANY(ARRAY[$2, $3]::uuid[])
            AND x.removed_at IS NULL AND x.item_references && i.item_references
            AND (x.source_id, x.item_key) NOT IN (
                (i.source_id, i.item_key), (d.source_id, d.item_key)
            )
    )
    AND NOT EXISTS (
        SELECT 1
        FROM sync_policy_sources l
        JOIN sync_policies other ON other.id = l.policy_id
        JOIN
            sync_catalogs c
            ON c.id = l.source_id
        WHERE
            other.enabled AND other.id <> p.policy_id
            AND c.catalog = dest.catalog AND l.role = 'destination'
    )
    AND NOT EXISTS (
        SELECT 1 FROM sync_writes w JOIN sync_runs r ON r.id = w.run_id
        WHERE
            r.policy_id = p.policy_id
            AND w.source_id = $3
            AND w.item_key = d.item_key
            AND w.status IN ('skipped', 'applied', 'uncertain')
            AND w.document #>> '{removalSource,revision}'
            = i.valid_from::text
    )
    AND NOT EXISTS (
        SELECT 1 FROM sources s JOIN connections c ON c.id = s.connection_id
        JOIN
            provider_deployments deployment
            ON deployment.provider_id = c.provider_id
        WHERE s.id IN ($2, $3) AND (
            deployment.artifact_id
            <> CASE
                WHEN s.id = $2 THEN i.version_artifact ELSE d.version_artifact
            END
            OR NOT COALESCE((
                SELECT
                    scan.status = 'complete'
                    AND h.artifact_id = deployment.artifact_id
                FROM catalog_scans scan
                LEFT JOIN catalog_checkpoints h ON h.scan_id = scan.id
                WHERE scan.source_id = s.id ORDER BY scan.revision DESC LIMIT 1
            ), FALSE)
        )
    )
"#,
        )
        .bind(policy)
        .bind(source)
        .bind(destination)
        .fetch_all(&self.0)
        .await?)
    }

    pub(crate) async fn confirm_untracked(
        &self,
        source: Uuid,
        destination: Uuid,
        removal: &Removal,
    ) -> Result<(), Error> {
        let mut tx = self.0.begin().await?;
        let lock: Option<Json<Lock>> = sqlx::query_scalar(
            r#"
SELECT l.document FROM catalog_locks l JOIN sync_catalogs c USING (catalog)
JOIN catalog_items d ON d.source_id = c.id AND d.item_key = l.item_key
JOIN catalog_items i ON i.source_id = $4 AND i.item_key = $5
WHERE
    c.id = $1 AND l.item_key = $2 AND l.field_key = $3
    AND i.valid_from = $6
    AND d.valid_from = $7
    AND NOT d.tracked
    AND NOT i.tracked
FOR UPDATE OF l
"#,
        )
        .bind(destination)
        .bind(&removal.destination.key)
        .bind(field_key(&Field::Tracking))
        .bind(source)
        .bind(&removal.source.key)
        .bind(removal.source_revision)
        .bind(removal.revision)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(Json(mut lock)) = lock
            && matches!(lock.mode, LockMode::UntilSourcesChange)
        {
            lock.baseline = Some(lock.value.clone());
            save_lock(&mut tx, destination, &lock).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
