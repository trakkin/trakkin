use std::collections::BTreeMap;

use sqlx::types::Json;
use uuid::Uuid;

use super::{SyncError, SyncStore, evidence::evidence_current};
use crate::models::{
    catalog::{Field, Item},
    sync::{ContentEvidence, Lock},
};

impl SyncStore {
    pub async fn destination_locks(
        &self,
        sources: &[Uuid],
    ) -> Result<BTreeMap<(Uuid, String), Vec<Lock>>, SyncError> {
        let rows: Vec<(Uuid, Json<Lock>)> = sqlx::query_as(
            r#"
SELECT s.id, l.document
FROM catalog_locks l JOIN sync_catalogs s USING (catalog)
WHERE s.id = any($1)
ORDER BY s.id, l.item_key, l.field_key
"#,
        )
        .bind(sources)
        .fetch_all(&self.pool)
        .await?;
        let mut locks = BTreeMap::<_, Vec<_>>::new();
        for (source, Json(lock)) in rows {
            locks
                .entry((source, lock.item_key.clone()))
                .or_default()
                .push(lock);
        }
        Ok(locks)
    }

    pub async fn locks(&self, source: Uuid, key: &str) -> Result<Vec<Lock>, SyncError> {
        let rows: Vec<Json<Lock>> = sqlx::query_scalar(
            r#"
SELECT document
FROM catalog_locks
WHERE
    catalog = (SELECT catalog FROM sync_catalogs WHERE id = $1)
    AND item_key = $2
ORDER BY field_key
"#,
        )
        .bind(source)
        .bind(key)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }

    pub(crate) async fn lock(
        &self,
        user_id: Uuid,
        source: Uuid,
        lock: &Lock,
        evidence: &ContentEvidence,
    ) -> Result<(), SyncError> {
        let mut tx = self.pool.begin().await?;
        if !evidence_current(&mut tx, user_id, evidence, None).await? {
            return Err(SyncError::Changed);
        }
        let Json(item): Json<Item> = sqlx::query_scalar(
            r#"
SELECT document FROM catalog_items
WHERE library_id = $1 AND item_key = $2 AND removed_at IS NULL
FOR UPDATE
"#,
        )
        .bind(source)
        .bind(&lock.item_key)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(SyncError::Changed)?;
        if item
            .state
            .as_ref()
            .and_then(|state| state.value(&lock.value.field))
            != Some(&lock.value.value)
        {
            return Err(SyncError::Changed);
        }
        save_lock(&mut tx, source, lock).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn unlock(&self, source: Uuid, item: &str, field: &Field) -> Result<(), SyncError> {
        sqlx::query(
            r#"
DELETE
FROM catalog_locks
WHERE
    catalog = (SELECT catalog FROM sync_catalogs WHERE id = $1)
    AND item_key = $2
    AND field_key = $3
"#,
        )
        .bind(source)
        .bind(item)
        .bind(field_key(field))
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}

pub(super) async fn save_lock(
    connection: &mut sqlx::PgConnection,
    source: Uuid,
    lock: &Lock,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
SELECT item_key FROM catalog_items
WHERE library_id = $1 AND item_key = $2 AND removed_at IS NULL
FOR UPDATE
"#,
    )
    .bind(source)
    .bind(&lock.item_key)
    .fetch_one(&mut *connection)
    .await?;
    sqlx::query(
        r#"
INSERT INTO catalog_locks (catalog, item_key, field_key, document)
SELECT catalog, $2 AS item_key, $3 AS field_key, $4 AS document
FROM sync_catalogs WHERE id = $1
ON CONFLICT (catalog, item_key, field_key) DO
UPDATE
    SET document = excluded.document
"#,
    )
    .bind(source)
    .bind(&lock.item_key)
    .bind(field_key(&lock.value.field))
    .bind(Json(lock))
    .execute(connection)
    .await?;
    Ok(())
}

pub(super) fn field_key(field: &Field) -> String {
    serde_json::to_string(field).expect("field serializes")
}
