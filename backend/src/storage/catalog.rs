use std::slice;

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgConnection, PgPool, types::Json};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::catalog::{Item, Source, SourceTarget},
};

const MAX_PAGE_SIZE: u32 = 100;

#[derive(Clone)]
pub struct CatalogStore(PgPool);

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("catalog storage failed: {0}")]
    Database(#[from] sqlx::Error),
    #[error("library does not exist")]
    SourceNotFound,
    #[error("item does not exist")]
    ItemNotFound,
    #[error("library is unavailable")]
    Unavailable,
    #[error("{0} has not been read yet")]
    NotScanned(String),
    #[error("{0}")]
    Invalid(&'static str),
}

#[derive(Debug, FromRow)]
pub struct Scan {
    pub id: Uuid,
    pub source_id: Uuid,
    pub status: ScanStatus,
    pub item_count: i32,
    pub started_at: Option<OffsetDateTime>,
    pub finished_at: Option<OffsetDateTime>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum ScanStatus {
    Queued,
    Running,
    Complete,
    Failed,
}

#[derive(Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct Browse {
    #[doc = "Key of the item to look inside. Leave it out for the top level."]
    pub parent: Option<String>,
    #[doc = "Case-insensitive substring of the item title, at any level."]
    pub search: Option<String>,
    #[doc = "Maximum items per page. Defaults to 100."]
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    #[doc = "Continue with `nextCursor` from the same library, parent and search."]
    pub cursor: Option<String>,
}

pub struct Page {
    pub items: Vec<Entry>,
    pub next_cursor: Option<String>,
}

#[derive(FromRow)]
pub struct Entry {
    #[sqlx(json, rename = "document")]
    pub item: Item,
    pub children: i64,
}

pub struct ItemDetail {
    pub entry: Entry,
    pub ancestors: Vec<Item>,
}

impl From<CatalogError> for ApplicationError {
    fn from(error: CatalogError) -> Self {
        let code = match error {
            CatalogError::Database(error) => {
                tracing::error!(%error, "catalog storage failed");
                return Self::internal("catalog storage failed");
            }
            CatalogError::SourceNotFound => ApplicationErrorCode::SourceNotFound,
            CatalogError::ItemNotFound => ApplicationErrorCode::ItemNotFound,
            CatalogError::Unavailable => ApplicationErrorCode::ConnectionUnavailable,
            CatalogError::NotScanned(_) => ApplicationErrorCode::SourceNotScanned,
            CatalogError::Invalid(_) => ApplicationErrorCode::InvalidRequest,
        };
        Self::new(code, error.to_string())
    }
}

impl CatalogStore {
    pub fn new(pool: PgPool) -> Self {
        Self(pool)
    }

    pub async fn source(&self, id: Uuid) -> Result<Source, CatalogError> {
        sqlx::query_as(
            r#"
SELECT id, connection_id, display_name
FROM sources
WHERE id = $1 AND removed_at IS NULL
"#,
        )
        .bind(id)
        .fetch_optional(&self.0)
        .await?
        .ok_or(CatalogError::SourceNotFound)
    }

    pub async fn target(&self, source: Uuid) -> Result<SourceTarget, CatalogError> {
        sqlx::query_as(
            r#"
SELECT
    s.id, c.id AS connection, c.provider_id AS provider,
    s.provider_key_namespace AS namespace,
    s.provider_key_value AS key, c.execution_revision AS revision
FROM sources s
JOIN connections c ON c.id = s.connection_id
WHERE
    s.id = $1
    AND s.removed_at IS NULL
    AND s.availability = 'available'
    AND c.status = 'ready'
"#,
        )
        .bind(source)
        .fetch_optional(&self.0)
        .await?
        .ok_or(CatalogError::Unavailable)
    }

    pub async fn browse(&self, source: Uuid, browse: Browse) -> Result<Page, CatalogError> {
        self.source(source).await?;
        let limit = browse.limit.unwrap_or(MAX_PAGE_SIZE);
        if !(1..=MAX_PAGE_SIZE).contains(&limit) {
            return Err(CatalogError::Invalid("limit must be between 1 and 100"));
        }
        let (order, title, key) = match browse.cursor.as_deref().map(decode_cursor).transpose()? {
            Some((order, title, key)) => (Some(order), Some(title), Some(key)),
            None => (None, None, None),
        };
        let mut items: Vec<Entry> = sqlx::query_as(
            r#"
SELECT
    item.document,
    (
        SELECT count(*)
        FROM catalog_items child
        WHERE
            child.source_id = item.source_id
            AND child.parent_key = item.item_key
    ) AS children
FROM catalog_items item
WHERE
    item.source_id = $1
    AND CASE
        WHEN $3::text IS NULL THEN item.parent_key IS NOT DISTINCT FROM $2::text
        ELSE strpos(lower(item.title), lower($3)) > 0
    END
    AND (
        $4::bigint[] IS NULL
        OR (item.sort_order, item.title, item.item_key) > ($4, $5, $6)
    )
ORDER BY item.sort_order, item.title, item.item_key
LIMIT $7
"#,
        )
        .bind(source)
        .bind(browse.parent)
        .bind(browse.search.filter(|search| !search.is_empty()))
        .bind(order)
        .bind(title)
        .bind(key)
        .bind(i64::from(limit) + 1)
        .fetch_all(&self.0)
        .await?;
        let next_cursor = if items.len() > limit as usize {
            items.truncate(limit as usize);
            items.last().map(|entry| encode_cursor(&entry.item))
        } else {
            None
        };
        Ok(Page { items, next_cursor })
    }

    pub async fn item(&self, source: Uuid, key: &str) -> Result<ItemDetail, CatalogError> {
        self.source(source).await?;
        let mut path: Vec<Entry> = sqlx::query_as(
            r#"
WITH RECURSIVE path AS (
    SELECT item_key, parent_key, document, 0 AS depth
    FROM catalog_items
    WHERE source_id = $1 AND item_key = $2
    UNION ALL
    SELECT
        parent.item_key,
        parent.parent_key,
        parent.document,
        path.depth + 1 AS depth
    FROM path
    INNER JOIN catalog_items parent
        ON parent.source_id = $1 AND parent.item_key = path.parent_key
) CYCLE item_key SET repeated USING visited
SELECT
    path.document,
    (
        SELECT count(*)
        FROM catalog_items child
        WHERE child.source_id = $1 AND child.parent_key = path.item_key
    ) AS children
FROM path
WHERE NOT path.repeated
ORDER BY path.depth DESC
"#,
        )
        .bind(source)
        .bind(key)
        .fetch_all(&self.0)
        .await?;
        let entry = path.pop().ok_or(CatalogError::ItemNotFound)?;
        let ancestors = path.into_iter().map(|entry| entry.item).collect();
        Ok(ItemDetail { entry, ancestors })
    }

    pub async fn items(&self, source: &Source) -> Result<Vec<Item>, CatalogError> {
        let mut transaction = self.0.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *transaction)
            .await?;
        let scanned: bool = sqlx::query_scalar(
            r#"
SELECT EXISTS(
    SELECT 1
    FROM catalog_scans
    WHERE source_id = $1 AND status = 'complete'
)
"#,
        )
        .bind(source.id)
        .fetch_one(&mut *transaction)
        .await?;
        if !scanned {
            return Err(CatalogError::NotScanned(source.display_name.clone()));
        }
        let items: Vec<Json<Item>> = sqlx::query_scalar(
            r#"
SELECT document
FROM catalog_items
WHERE source_id = $1
ORDER BY sort_order, title, item_key
"#,
        )
        .bind(source.id)
        .fetch_all(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(items.into_iter().map(|Json(item)| item).collect())
    }

    pub async fn schedule_scans(&self) -> Result<bool, CatalogError> {
        let queued = sqlx::query(
            r#"
INSERT INTO catalog_scans (source_id, status)
SELECT source.id, 'queued' AS status
FROM sources source
JOIN connections connection ON connection.id = source.connection_id
WHERE
    source.availability = 'available'
    AND connection.status = 'ready'
    AND NOT EXISTS (
        SELECT 1
        FROM catalog_scans scan
        WHERE
            scan.source_id = source.id
            AND scan.requested_at > current_timestamp - interval '1 day'
    )
ON CONFLICT DO NOTHING
"#,
        )
        .execute(&self.0)
        .await?;
        Ok(queued.rows_affected() > 0)
    }

    pub async fn queue(&self, source: Uuid) -> Result<Scan, CatalogError> {
        self.source(source).await?;
        sqlx::query(
            r#"
INSERT INTO catalog_scans (source_id, status)
VALUES ($1, 'queued')
ON CONFLICT DO NOTHING
"#,
        )
        .bind(source)
        .execute(&self.0)
        .await?;
        self.latest(source)
            .await?
            .ok_or(CatalogError::SourceNotFound)
    }

    pub async fn latest(&self, source: Uuid) -> Result<Option<Scan>, CatalogError> {
        self.source(source).await?;
        Ok(sqlx::query_as(
            r#"
SELECT id, source_id, status, item_count, started_at, finished_at, error
FROM catalog_scans
WHERE source_id = $1
ORDER BY revision DESC
LIMIT 1
"#,
        )
        .bind(source)
        .fetch_optional(&self.0)
        .await?)
    }

    pub async fn claim(&self) -> Result<Option<Scan>, CatalogError> {
        Ok(sqlx::query_as(
            r#"
UPDATE catalog_scans
SET status = 'running', started_at = current_timestamp
WHERE
    id = (
        SELECT id
        FROM catalog_scans
        WHERE status = 'queued'
        ORDER BY revision
        LIMIT 1
        FOR UPDATE SKIP LOCKED
    )
RETURNING id, source_id, status, item_count, started_at, finished_at, error
"#,
        )
        .fetch_optional(&self.0)
        .await?)
    }

    pub async fn recover(&self) -> Result<(), CatalogError> {
        sqlx::query(
            r#"
UPDATE catalog_scans
SET status = 'queued', started_at = NULL
WHERE status = 'running'
"#,
        )
        .execute(&self.0)
        .await?;
        Ok(())
    }

    pub async fn record_page(&self, scan: &Scan, items: &[Item]) -> Result<(), CatalogError> {
        let mut transaction = self.0.begin().await?;
        put_items(&mut transaction, scan.source_id, items, scan.started_at).await?;
        let keys: Vec<_> = items.iter().map(|item| item.key.as_str()).collect();
        sqlx::query(
            r#"
INSERT INTO catalog_sightings (scan_id, item_key)
SELECT $1 AS scan_id, item_key
FROM unnest($2::text[]) AS item_key
ON CONFLICT DO NOTHING
"#,
        )
        .bind(scan.id)
        .bind(&keys)
        .execute(&mut *transaction)
        .await?;
        sqlx::query(
            r#"
UPDATE catalog_scans
SET item_count = (SELECT count(*) FROM catalog_sightings WHERE scan_id = $1)
WHERE id = $1
"#,
        )
        .bind(scan.id)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    // Only a scan that saw the whole library knows what was removed from it.
    pub async fn complete(&self, scan: &Scan) -> Result<(), CatalogError> {
        let mut transaction = self.0.begin().await?;
        sqlx::query(
            r#"
DELETE FROM catalog_items item
WHERE
    item.source_id = $1
    AND item.observed_at < $3
    AND NOT EXISTS (
        SELECT 1
        FROM catalog_sightings sighting
        WHERE sighting.scan_id = $2 AND sighting.item_key = item.item_key
    )
"#,
        )
        .bind(scan.source_id)
        .bind(scan.id)
        .bind(scan.started_at)
        .execute(&mut *transaction)
        .await?;
        sqlx::query(
            r#"
UPDATE catalog_scans
SET status = 'complete', finished_at = current_timestamp
WHERE id = $1
"#,
        )
        .bind(scan.id)
        .execute(&mut *transaction)
        .await?;
        forget_sightings(&mut transaction, scan.id).await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn record(&self, source: Uuid, item: &Item) -> Result<(), CatalogError> {
        let mut connection = self.0.acquire().await?;
        put_items(&mut connection, source, slice::from_ref(item), None).await?;
        Ok(())
    }

    pub async fn fail(&self, scan: &Scan, error: &str) -> Result<(), CatalogError> {
        let mut transaction = self.0.begin().await?;
        sqlx::query(
            r#"
UPDATE catalog_scans
SET status = 'failed', error = $2, finished_at = current_timestamp
WHERE id = $1
"#,
        )
        .bind(scan.id)
        .bind(error)
        .execute(&mut *transaction)
        .await?;
        forget_sightings(&mut transaction, scan.id).await?;
        transaction.commit().await?;
        Ok(())
    }
}

async fn forget_sightings(db: &mut PgConnection, scan: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM catalog_sightings WHERE scan_id = $1")
        .bind(scan)
        .execute(db)
        .await?;
    Ok(())
}

// A scan can take minutes. Items written since it started are newer than what it read.
async fn put_items(
    db: &mut PgConnection,
    source: Uuid,
    items: &[Item],
    scan_started_at: Option<OffsetDateTime>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
INSERT INTO catalog_items (
    source_id, item_key, parent_key, sort_order, title, document
)
SELECT DISTINCT ON (item.key)
    $1 AS source_id,
    item.key,
    item.parent,
    item."order",
    item.title,
    document.value
FROM jsonb_array_elements($2) document
CROSS JOIN
    LATERAL jsonb_to_record(document.value) AS item (
        key TEXT, parent TEXT, "order" BIGINT[], title TEXT
    )
ON CONFLICT (source_id, item_key) DO UPDATE SET
    parent_key = excluded.parent_key,
    sort_order = excluded.sort_order,
    title = excluded.title,
    document = excluded.document,
    observed_at = excluded.observed_at
WHERE $3::TIMESTAMPTZ IS NULL OR catalog_items.observed_at < $3
"#,
    )
    .bind(source)
    .bind(Json(items))
    .bind(scan_started_at)
    .execute(db)
    .await?;
    Ok(())
}

fn encode_cursor(item: &Item) -> String {
    let position = (&item.order, &item.title, &item.key);
    hex::encode(serde_json::to_vec(&position).expect("a cursor serializes"))
}

fn decode_cursor(text: &str) -> Result<(Vec<i64>, String, String), CatalogError> {
    hex::decode(text)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or(CatalogError::Invalid("invalid cursor"))
}
