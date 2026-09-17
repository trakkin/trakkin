mod browse;

pub use browse::{Browse, Entry, Page};

use std::slice;

use serde::Serialize;
use sqlx::{FromRow, PgConnection, PgPool, types::Json};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::catalog::{Item, SourceTarget},
};

#[derive(Clone)]
pub struct CatalogStore(PgPool);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("catalog source is unavailable")]
    Unavailable,
    #[error("{0} has not been read yet")]
    NotScanned(String),
    #[error("invalid catalog query: {0}")]
    Invalid(String),
}

#[derive(Debug, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "One pass over a library.")]
pub struct Scan {
    pub id: Uuid,
    pub source_id: Uuid,
    pub status: ScanStatus,
    pub item_count: i32,
    #[serde(with = "time::serde::rfc3339::option")]
    pub started_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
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

#[derive(FromRow)]
struct TargetRow {
    id: Uuid,
    connection: Uuid,
    provider: String,
    namespace: String,
    key: String,
    revision: i64,
}

impl From<Error> for ApplicationError {
    fn from(error: Error) -> Self {
        let code = match error {
            Error::Unavailable => ApplicationErrorCode::SourceNotFound,
            Error::NotScanned(_) => ApplicationErrorCode::SourceNotScanned,
            Error::Invalid(_) => ApplicationErrorCode::InvalidRequest,
            Error::Database(error) => {
                tracing::error!(%error, "catalog storage failed");
                return Self::internal("catalog storage failed");
            }
        };
        Self::new(code, error.to_string())
    }
}

impl From<TargetRow> for SourceTarget {
    fn from(row: TargetRow) -> Self {
        Self {
            id: row.id,
            connection: row.connection,
            provider: row.provider,
            namespace: row.namespace,
            key: row.key,
            revision: row.revision,
        }
    }
}

impl CatalogStore {
    pub fn new(pool: PgPool) -> Self {
        Self(pool)
    }

    pub async fn require(&self, source: Uuid) -> Result<(), Error> {
        let exists: bool = sqlx::query_scalar(
            r#"
SELECT EXISTS(
    SELECT 1
    FROM sources
    WHERE id = $1 AND removed_at IS NULL
)
"#,
        )
        .bind(source)
        .fetch_one(&self.0)
        .await?;
        exists.then_some(()).ok_or(Error::Unavailable)
    }

    pub async fn target(&self, source: Uuid) -> Result<SourceTarget, Error> {
        let row: TargetRow = sqlx::query_as(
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
        .ok_or(Error::Unavailable)?;
        Ok(row.into())
    }

    pub async fn items(&self, source: Uuid) -> Result<Vec<Item>, Error> {
        let mut transaction = self.0.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *transaction)
            .await?;
        let (display_name, scanned): (String, bool) = sqlx::query_as(
            r#"
SELECT
    display_name,
    EXISTS(
        SELECT 1
        FROM catalog_scans
        WHERE source_id = $1 AND status = 'complete'
    ) AS scanned
FROM sources
WHERE id = $1 AND removed_at IS NULL
"#,
        )
        .bind(source)
        .fetch_optional(&mut *transaction)
        .await?
        .ok_or(Error::Unavailable)?;
        if !scanned {
            return Err(Error::NotScanned(display_name));
        }
        let items: Vec<Json<Item>> = sqlx::query_scalar(
            r#"
SELECT document
FROM catalog_items
WHERE source_id = $1
ORDER BY sort_order, title, item_key
"#,
        )
        .bind(source)
        .fetch_all(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(items.into_iter().map(|Json(item)| item).collect())
    }

    pub async fn schedule_scans(&self) -> Result<bool, Error> {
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

    pub async fn queue(&self, source: Uuid) -> Result<Scan, Error> {
        self.require(source).await?;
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
        self.latest(source).await?.ok_or(Error::Unavailable)
    }

    pub async fn latest(&self, source: Uuid) -> Result<Option<Scan>, Error> {
        self.require(source).await?;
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

    pub async fn claim(&self) -> Result<Option<Scan>, Error> {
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

    pub async fn recover(&self) -> Result<(), Error> {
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

    pub async fn record_page(&self, scan: &Scan, items: &[Item]) -> Result<(), Error> {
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
    pub async fn complete(&self, scan: &Scan) -> Result<(), Error> {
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

    pub async fn record(&self, source: Uuid, item: &Item) -> Result<(), Error> {
        let mut connection = self.0.acquire().await?;
        put_items(&mut connection, source, slice::from_ref(item), None).await?;
        Ok(())
    }

    pub async fn fail(&self, scan: &Scan, error: &str) -> Result<(), Error> {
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
    source_id, item_key, parent_key, sort_order, title, document, tracked
)
SELECT DISTINCT ON (item.key)
    $1 AS source_id,
    item.key,
    item.parent,
    item."order",
    item.title,
    document.value,
    coalesce((document.value #>> '{state,tracked}')::BOOLEAN, TRUE) AS tracked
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
    tracked = excluded.tracked,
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
