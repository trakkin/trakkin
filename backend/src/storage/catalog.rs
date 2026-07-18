use std::slice;

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgConnection, PgPool, types::Json};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::models::catalog::{Item, Source};

const MAX_PAGE_SIZE: u32 = 100;

#[derive(Clone)]
pub struct CatalogStore(PgPool);

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error("catalog storage failed: {0}")]
    Database(#[from] sqlx::Error),
    #[error("library does not exist")]
    SourceNotFound,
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
    #[doc = "Case-insensitive substring of the item title."]
    pub search: Option<String>,
    #[doc = "Maximum items per page. Defaults to 100."]
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    #[doc = "Continue with `nextCursor` from the same library and search."]
    pub cursor: Option<String>,
}

pub struct Page {
    pub items: Vec<Item>,
    pub next_cursor: Option<String>,
}

impl CatalogStore {
    pub fn new(pool: PgPool) -> Self {
        Self(pool)
    }

    pub async fn source(&self, id: Uuid) -> Result<Source, CatalogError> {
        sqlx::query_as(
            r#"
SELECT id, connection_id, source_key, display_name
FROM sources
WHERE id = $1 AND removed_at IS NULL
"#,
        )
        .bind(id)
        .fetch_optional(&self.0)
        .await?
        .ok_or(CatalogError::SourceNotFound)
    }

    pub async fn browse(&self, source: Uuid, browse: Browse) -> Result<Page, CatalogError> {
        self.source(source).await?;
        let limit = browse.limit.unwrap_or(MAX_PAGE_SIZE);
        if !(1..=MAX_PAGE_SIZE).contains(&limit) {
            return Err(CatalogError::Invalid("limit must be between 1 and 100"));
        }
        let (title, key) = browse
            .cursor
            .as_deref()
            .map(decode_cursor)
            .transpose()?
            .unzip();
        let mut items: Vec<Item> = sqlx::query_as(
            r#"
SELECT item_key, title, item_references, completed
FROM catalog_items
WHERE
    source_id = $1
    AND ($2::text IS NULL OR strpos(lower(title), lower($2)) > 0)
    AND ($3::text IS NULL OR (title, item_key) > ($3, $4))
ORDER BY title, item_key
LIMIT $5
"#,
        )
        .bind(source)
        .bind(browse.search)
        .bind(title)
        .bind(key)
        .bind(i64::from(limit) + 1)
        .fetch_all(&self.0)
        .await?;
        let next_cursor = if items.len() > limit as usize {
            items.truncate(limit as usize);
            items.last().map(encode_cursor)
        } else {
            None
        };
        Ok(Page { items, next_cursor })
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
        let items = sqlx::query_as(
            r#"
SELECT item_key, title, item_references, completed
FROM catalog_items
WHERE source_id = $1
ORDER BY title, item_key
"#,
        )
        .bind(source.id)
        .fetch_all(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(items)
    }

    pub async fn schedule_scans(&self) -> Result<(), CatalogError> {
        sqlx::query(
            r#"
INSERT INTO catalog_scans (source_id, status)
SELECT source.id, 'queued' AS status
FROM sources source
WHERE
    source.removed_at IS NULL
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
        Ok(())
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

    pub async fn complete(&self, scan: &Scan, items: &[Item]) -> Result<(), CatalogError> {
        let mut transaction = self.0.begin().await?;
        let keys: Vec<_> = items.iter().map(|item| item.key.as_str()).collect();
        sqlx::query(
            r#"
DELETE FROM catalog_items
WHERE source_id = $1 AND item_key <> ALL($2) AND observed_at < $3
"#,
        )
        .bind(scan.source_id)
        .bind(&keys)
        .bind(scan.started_at)
        .execute(&mut *transaction)
        .await?;
        put_items(&mut transaction, scan.source_id, items, scan.started_at).await?;
        sqlx::query(
            r#"
UPDATE catalog_scans
SET status = 'complete', item_count = $2, finished_at = current_timestamp
WHERE id = $1
"#,
        )
        .bind(scan.id)
        .bind(i32::try_from(items.len()).unwrap_or(i32::MAX))
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(())
    }

    pub async fn record(&self, source: Uuid, item: &Item) -> Result<(), CatalogError> {
        let mut connection = self.0.acquire().await?;
        put_items(&mut connection, source, slice::from_ref(item), None).await?;
        Ok(())
    }

    pub async fn fail(&self, scan: &Scan, error: &str) -> Result<(), CatalogError> {
        sqlx::query(
            r#"
UPDATE catalog_scans
SET status = 'failed', error = $2, finished_at = current_timestamp
WHERE id = $1
"#,
        )
        .bind(scan.id)
        .bind(error)
        .execute(&self.0)
        .await?;
        Ok(())
    }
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
    source_id, item_key, title, item_references, completed
)
SELECT $1 AS source_id, item.key, item.title, item."references", item.completed
FROM jsonb_to_recordset($2) AS item (
    key TEXT, title TEXT, "references" TEXT [], completed BOOLEAN
)
ON CONFLICT (source_id, item_key) DO UPDATE SET
    title = excluded.title,
    item_references = excluded.item_references,
    completed = excluded.completed,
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
    hex::encode(serde_json::to_vec(&(&item.title, &item.key)).expect("a cursor serializes"))
}

fn decode_cursor(text: &str) -> Result<(String, String), CatalogError> {
    hex::decode(text)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or(CatalogError::Invalid("invalid cursor"))
}
