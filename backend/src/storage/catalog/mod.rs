mod browse;
mod events;
mod filters;
mod identifiers;
mod observations;
mod projection;
mod recovery;
mod search;
mod snapshot;

pub use browse::{Ancestor, Browse, Entry, Page};
pub use filters::CatalogFilter;
pub(crate) use observations::record_observation;
pub use recovery::{Checkpoint, Version};
pub(crate) use snapshot::{Scope, Snapshot, revisions};

use serde::Serialize;
use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::{
        catalog::{Item, LibraryTarget},
        cron,
    },
};
use observations::{Observation, ScanStamp, record_items};

#[derive(Clone)]
pub struct CatalogStore {
    pool: PgPool,
}

#[derive(Debug, thiserror::Error)]
pub enum CatalogError {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error("The library is unavailable.")]
    Unavailable,
    #[error("The library changed during the scan.")]
    Changed,
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "One pass over a library. A scan can finish reading items while history is still catching up."
)]
pub struct Scan {
    pub id: Uuid,
    pub library_id: Uuid,
    pub status: ScanStatus,
    pub item_count: i32,
    pub error: Option<String>,
    #[sqlx(default)]
    /// Next automatic retry for this library, in Unix milliseconds.
    pub retry_at: Option<i64>,
    #[sqlx(default)]
    /// Completion time of the last successful full scan, in Unix milliseconds.
    pub last_complete_at: Option<i64>,
    #[sqlx(default)]
    /// History checkpoint time in Unix milliseconds.
    pub history_through: Option<i64>,
    #[sqlx(default)]
    /// The provider has another page of history to read.
    pub history_pending: Option<bool>,
    #[sqlx(default)]
    pub history_error: Option<String>,
    #[sqlx(default)]
    /// Trakkin is checking whether previously seen items missing from the listing still exist.
    pub confirmations_pending: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[schema(
    description = "`partial` means the scan could not confirm the whole library. Do not treat missing items as deletions."
)]
pub enum ScanStatus {
    Queued,
    Running,
    Complete,
    Partial,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, FromRow)]
pub struct FollowKey {
    pub library_id: Uuid,
    pub user_id: Uuid,
    pub connection: Uuid,
    pub revision: i64,
    pub artifact: Uuid,
}

#[derive(FromRow)]
struct TargetRow {
    id: Uuid,
    connection: Uuid,
    provider: String,
    artifact: Uuid,
    namespace: String,
    key: String,
    revision: i64,
}

impl From<CatalogError> for ApplicationError {
    #[track_caller]
    fn from(error: CatalogError) -> Self {
        match error {
            CatalogError::Unavailable => {
                Self::new(ApplicationErrorCode::LibraryNotFound, error.to_string())
            }
            CatalogError::Invalid(_) | CatalogError::Changed => {
                Self::new(ApplicationErrorCode::InvalidRequest, error.to_string())
            }
            CatalogError::Database(error) => error.into(),
        }
    }
}

impl From<TargetRow> for LibraryTarget {
    fn from(row: TargetRow) -> Self {
        Self {
            id: row.id,
            connection: row.connection,
            provider: row.provider,
            artifact: row.artifact,
            namespace: row.namespace,
            key: row.key,
            revision: row.revision,
        }
    }
}

impl CatalogStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn require_ownership(
        &self,
        user_id: Uuid,
        library_id: Uuid,
    ) -> Result<(), CatalogError> {
        Self::require_ownership_in(&self.pool, user_id, library_id).await
    }

    async fn require_ownership_in<'a>(
        tx: impl sqlx::PgExecutor<'a>,
        user_id: Uuid,
        library_id: Uuid,
    ) -> Result<(), CatalogError> {
        let owned: bool = sqlx::query_scalar(
            r#"
SELECT EXISTS(
    SELECT 1
    FROM libraries s
    JOIN connections c ON c.id = s.connection_id
    WHERE
        s.id = $1
        AND c.user_id = $2
        AND s.included
        AND s.removed_at IS NULL
)
"#,
        )
        .bind(library_id)
        .bind(user_id)
        .fetch_one(tx)
        .await?;
        owned.then_some(()).ok_or(CatalogError::Unavailable)
    }

    pub async fn target(&self, library_id: Uuid) -> Result<LibraryTarget, CatalogError> {
        let row: TargetRow = sqlx::query_as(
            r#"
SELECT
    s.id, c.id AS connection, c.provider_id AS provider,
    p.artifact_id AS artifact, s.provider_key_namespace AS namespace,
    s.provider_key_value AS key, c.execution_revision AS revision
FROM libraries s
JOIN connections c ON c.id = s.connection_id
JOIN providers p ON p.provider_id = c.provider_id
WHERE
    s.id = $1
    AND s.included AND s.removed_at IS NULL
    AND s.availability = 'available'
    AND c.status = 'ready'
"#,
        )
        .bind(library_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(CatalogError::Unavailable)?;
        Ok(row.into())
    }

    pub async fn queue(&self, user_id: Uuid, library_id: Uuid) -> Result<Scan, CatalogError> {
        self.require_ownership(user_id, library_id).await?;
        sqlx::query(
            r#"
INSERT INTO catalog_scans (
    id,
    library_id, status
)
VALUES (gen_random_uuid(), $1, 'queued') ON CONFLICT DO NOTHING
"#,
        )
        .bind(library_id)
        .execute(&self.pool)
        .await?;
        self.latest(user_id, library_id)
            .await?
            .ok_or(CatalogError::Unavailable)
    }

    pub async fn latest(
        &self,
        user_id: Uuid,
        library_id: Uuid,
    ) -> Result<Option<Scan>, CatalogError> {
        self.require_ownership(user_id, library_id).await?;
        Ok(sqlx::query_as(
            r#"
SELECT
    scan.id, scan.library_id, scan.status, scan.item_count, scan.error,
    (
        SELECT (extract(EPOCH FROM max(finished_at)) * 1000)::bigint
        FROM catalog_scans WHERE library_id = $1 AND status = 'complete'
    ) AS last_complete_at,
    scan.confirmations_pending, scan.history_error,
    CASE
        WHEN
            scan.finished_at IS NOT NULL
            AND c.status = 'ready'
            AND s.availability = 'available'
            THEN (extract(EPOCH FROM scan.retry_at) * 1000)::bigint
    END AS retry_at,
    (extract(EPOCH FROM checkpoint.completed_through) * 1000)::bigint
        AS history_through,
    checkpoint.cursor IS NOT NULL AS history_pending
FROM catalog_scans AS scan
JOIN libraries s ON s.id = scan.library_id
JOIN connections c ON c.id = s.connection_id
LEFT JOIN providers p ON p.provider_id = c.provider_id
LEFT JOIN
    catalog_event_cursors AS checkpoint
    ON
        scan.library_id = checkpoint.library_id
        AND checkpoint.connection_revision = c.execution_revision
        AND checkpoint.artifact_id = p.artifact_id
WHERE scan.library_id = $1
ORDER BY scan.revision DESC
LIMIT 1
"#,
        )
        .bind(library_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn followed_libraries(&self) -> Result<Vec<FollowKey>, CatalogError> {
        Ok(sqlx::query_as(
            r#"
SELECT
    s.id AS library_id, c.user_id, c.id AS connection,
    c.execution_revision AS revision, p.artifact_id AS artifact
FROM libraries s
JOIN connections c ON c.id = s.connection_id
JOIN providers p ON p.provider_id = c.provider_id
JOIN catalog_library_updates u ON u.library_id = s.id
WHERE
    s.included AND s.removed_at IS NULL
    AND s.availability = 'available'
    AND c.status = 'ready' AND c.automatic
    AND (u.profile ->> 'follow') IS NOT NULL
ORDER BY s.id
"#,
        )
        .fetch_all(&self.pool)
        .await?)
    }

    async fn start_timed_scans(&self) -> Result<bool, CatalogError> {
        let mut tx = self.pool.begin().await?;
        let now = OffsetDateTime::now_utc();
        let due: Vec<(Uuid, String)> = sqlx::query_as(
            r#"
SELECT id, timer FROM connections
WHERE next_scan_at <= $1 AND status = 'ready'
ORDER BY next_scan_at
LIMIT 32
FOR UPDATE SKIP LOCKED
"#,
        )
        .bind(now)
        .fetch_all(&mut *tx)
        .await?;
        for (connection, timer) in &due {
            let next =
                cron::next(timer, now).map_err(|error| CatalogError::Invalid(error.to_string()))?;
            sqlx::query("UPDATE connections SET next_scan_at = $2 WHERE id = $1")
                .bind(connection)
                .bind(next)
                .execute(&mut *tx)
                .await?;
            queue_scans(&mut tx, *connection).await?;
        }
        tx.commit().await?;
        Ok(!due.is_empty())
    }

    /// Automatic scans count from the last full scan. Timers follow the wall clock.
    pub async fn schedule_scans(&self) -> Result<bool, CatalogError> {
        let timed = self.start_timed_scans().await?;
        let queued = sqlx::query(
            r#"
INSERT INTO catalog_scans (id, library_id, status, retries)
SELECT
    gen_random_uuid() AS scan_id, s.id, 'queued' AS status,
    CASE
        WHEN
            last_scan.status IN ('failed', 'partial')
            OR last_scan.history_error IS NOT NULL
            THEN last_scan.retries + 1
        ELSE 0
    END AS retries
FROM libraries s
JOIN connections c ON c.id = s.connection_id
JOIN catalog_library_updates u ON u.library_id = s.id
LEFT JOIN connection_discoveries d ON d.connection_id = c.id
LEFT JOIN LATERAL (
    SELECT status, finished_at, retry_at, retries, history_error
    FROM catalog_scans
    WHERE library_id = s.id
    ORDER BY revision DESC LIMIT 1
) last_scan ON TRUE
WHERE
    s.included AND s.removed_at IS NULL AND s.availability = 'available'
    AND c.status = 'ready'
    AND (d.terminal OR d.id IS NULL)
    AND (
        last_scan.status IS NULL
        OR last_scan.retry_at <= current_timestamp
        OR (
            c.automatic AND last_scan.retry_at IS NULL
            AND last_scan.finished_at + coalesce(
                (u.profile ->> 'scanIntervalSeconds')::BIGINT, 86400
            ) * INTERVAL '1 second' <= current_timestamp
        )
    )
ORDER BY last_scan.finished_at NULLS FIRST, s.id
LIMIT 32 ON CONFLICT DO NOTHING
"#,
        )
        .execute(&self.pool)
        .await?;
        Ok(timed || queued.rows_affected() > 0)
    }

    pub async fn callback_key(
        &self,
        user_id: Uuid,
        connection: Uuid,
    ) -> Result<Option<Uuid>, CatalogError> {
        Ok(sqlx::query_scalar(
            r#"
SELECT callback_key
FROM connections
WHERE
    id = $1
    AND user_id = $2
    AND status = 'ready'
"#,
        )
        .bind(connection)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub(crate) async fn callback_libraries(
        &self,
        key: Uuid,
    ) -> Result<Vec<LibraryTarget>, CatalogError> {
        let rows = sqlx::query_as::<_, TargetRow>(
            r#"
SELECT
    s.id, c.id AS connection, c.provider_id AS provider,
    p.artifact_id AS artifact, s.provider_key_namespace AS namespace,
    s.provider_key_value AS key, c.execution_revision AS revision
FROM libraries s
JOIN connections c ON c.id = s.connection_id
JOIN providers p ON p.provider_id = c.provider_id
WHERE
    c.callback_key = $1
    AND s.included AND s.removed_at IS NULL
    AND s.availability = 'available'
    AND c.status = 'ready'
ORDER BY s.id
"#,
        )
        .bind(key)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub(crate) async fn queue_signal(&self, target: &LibraryTarget) -> Result<(), CatalogError> {
        let mut tx = self.pool.begin().await?;
        check_target(&mut tx, target).await?;
        sqlx::query(
            r#"
INSERT INTO catalog_scans (id, library_id, status)
SELECT gen_random_uuid() AS scan_id, $1 AS library_id, 'queued' AS status
WHERE
    NOT coalesce((
        SELECT status = 'failed' AND retry_at > current_timestamp
        FROM catalog_scans WHERE library_id = $1 ORDER BY revision DESC LIMIT 1
    ), FALSE)
ON CONFLICT (library_id) WHERE status IN ('queued', 'running')
DO UPDATE
    SET retry_at = current_timestamp
    WHERE catalog_scans.status = 'running' AND catalog_scans.retry_at IS NULL
"#,
        )
        .bind(target.id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn claim(&self) -> Result<Option<Scan>, CatalogError> {
        self.claim_scan(None).await
    }

    pub(crate) async fn claim_scan(&self, id: Option<Uuid>) -> Result<Option<Scan>, CatalogError> {
        Ok(sqlx::query_as(
            r#"
WITH queued AS (
    SELECT scan.id
    FROM catalog_scans scan
    JOIN libraries l ON l.id = scan.library_id
    WHERE
        scan.status = 'queued' AND ($1::uuid IS NULL OR scan.id = $1)
        AND NOT EXISTS (
            SELECT 1 FROM connection_discoveries d
            WHERE d.connection_id = l.connection_id AND NOT d.terminal
        )
    ORDER BY scan.revision
    FOR NO KEY UPDATE OF l, scan SKIP LOCKED
    LIMIT 1
)

UPDATE catalog_scans
SET status = 'running', started_at = current_timestamp
FROM queued
WHERE catalog_scans.id = queued.id
RETURNING catalog_scans.id, library_id, status, item_count, error
"#,
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn requeue_interrupted(&self) -> Result<(), CatalogError> {
        sqlx::query(
            r#"
UPDATE catalog_scans
SET
    status = 'failed',
    error = 'scan interrupted',
    retry_at = CURRENT_TIMESTAMP,
    finished_at = CURRENT_TIMESTAMP
WHERE status = 'running'
"#,
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn confirming(&self, scan: Uuid) -> Result<(), CatalogError> {
        if sqlx::query(
            r#"
UPDATE catalog_scans SET confirmations_pending = TRUE
WHERE id = $1 AND status = 'running'
"#,
        )
        .bind(scan)
        .execute(&self.pool)
        .await?
        .rows_affected()
            != 1
        {
            return Err(CatalogError::Changed);
        }
        Ok(())
    }

    pub(crate) async fn history_retry(
        &self,
        scan: Uuid,
        reason: Option<&str>,
        delay: i64,
    ) -> Result<(), CatalogError> {
        sqlx::query(
            r#"
UPDATE catalog_scans
SET history_error = $2, retry_at = scan_retry_at(library_id, retries, $3)
WHERE id = $1
"#,
        )
        .bind(scan)
        .bind(reason)
        .bind(delay)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn unseen_items(
        &self,
        library_id: Uuid,
        scan: Uuid,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<String>, CatalogError> {
        Ok(sqlx::query_scalar(
            r#"
SELECT item.item_key
FROM catalog_items item
JOIN catalog_sightings seen USING (library_id, item_key)
JOIN catalog_scans scan ON scan.library_id = item.library_id
WHERE
    item.library_id = $1
    AND scan.id = $2
    AND scan.status = 'running'
    AND item.tracked
    AND item.removed_at IS NULL
    AND seen.scan_id IS DISTINCT FROM scan.id
    AND seen.observed_at <= scan.started_at
    AND ($3::text IS NULL OR item.item_key > $3)
ORDER BY item.item_key
LIMIT $4
"#,
        )
        .bind(library_id)
        .bind(scan)
        .bind(after)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn put_page(
        &self,
        target: &LibraryTarget,
        scan: Uuid,
        items: &[Item],
        absent: &[String],
        terminal: Option<ScanStatus>,
    ) -> Result<(), CatalogError> {
        let mut tx = self.pool.begin().await?;
        let user_id = check_target(&mut tx, target).await?;
        let started_at: time::OffsetDateTime = sqlx::query_scalar(
            r#"
SELECT started_at
FROM catalog_scans
WHERE id = $1 AND library_id = $2 AND status = 'running'
"#,
        )
        .bind(scan)
        .bind(target.id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(CatalogError::Changed)?;
        let initialized: bool = sqlx::query_scalar(
            r#"
SELECT EXISTS(
    SELECT 1
    FROM catalog_scans
    WHERE
        library_id = $1
        AND status IN ('complete', 'partial')
)
"#,
        )
        .bind(target.id)
        .fetch_one(&mut *tx)
        .await?;
        let changes = record_items(
            &mut tx,
            target.id,
            user_id,
            items,
            Observation {
                artifact: target.artifact,
                scan: Some(ScanStamp {
                    id: scan,
                    started_at,
                }),
                activity: initialized,
                write: None,
            },
        )
        .await?;
        let mut removed = false;
        let changed = sqlx::query(
            r#"
UPDATE catalog_scans
SET
    confirmations_pending
    = CASE WHEN $3 = 'complete' THEN FALSE ELSE confirmations_pending END,
    retry_at
    = CASE
        WHEN
            $3 = 'partial'
            THEN coalesce(retry_at, scan_retry_at(library_id, retries, 3600))
        ELSE retry_at
    END,
    item_count = item_count + $2, status = coalesce(
        $3,
        status), finished_at = CASE
        WHEN $3 IS NULL THEN NULL
        ELSE current_timestamp
    END
WHERE
    id = $1
    AND status = 'running'
"#,
        )
        .bind(scan)
        .bind(
            i32::try_from(items.len())
                .map_err(|_| CatalogError::Invalid("too many items".into()))?,
        )
        .bind(terminal)
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() != 1 {
            return Err(CatalogError::Changed);
        }
        if !absent.is_empty() {
            removed = sqlx::query(
                r#"
UPDATE catalog_items item
SET
    removed_at = clock_timestamp(), version_at = clock_timestamp(),
    version_artifact = $5, version_write = NULL, version_scan = $2,
    valid_from
    = (SELECT revision + 1 FROM catalog_library_updates WHERE library_id = $1)
FROM catalog_sightings seen
WHERE
    item.library_id = $1 AND item.item_key = any($4)
    AND item.tracked AND item.removed_at IS NULL
    AND seen.library_id = item.library_id AND seen.item_key = item.item_key
    AND seen.scan_id IS DISTINCT FROM $2 AND seen.observed_at <= $3
"#,
            )
            .bind(target.id)
            .bind(scan)
            .bind(started_at)
            .bind(absent)
            .bind(target.artifact)
            .execute(&mut *tx)
            .await?
            .rows_affected()
                > 0;
        }
        if removed {
            advance(&mut tx, target.id, true).await?;
        } else if !changes.any() && !initialized && terminal.is_some() {
            advance(&mut tx, target.id, false).await?;
        }
        if terminal == Some(ScanStatus::Complete) {
            sqlx::query(
                r#"
UPDATE catalog_library_updates
SET restore_pending = FALSE, revision = revision + 1
WHERE library_id = $1 AND restore_pending AND NOT EXISTS (
    SELECT 1 FROM sync_writes
    WHERE
        library_id = $1 AND attempts > 0 AND acknowledged_at IS NULL
        AND status IN ('uncertain', 'dispatching', 'reading_back')
)
"#,
            )
            .bind(target.id)
            .execute(&mut *tx)
            .await?;
            sqlx::query("SELECT checkpoint_catalog($1, $2, $3, NULL)")
                .bind(target.id)
                .bind(target.artifact)
                .bind(scan)
                .execute(&mut *tx)
                .await?;
        }
        if let Some(status) = terminal {
            sqlx::query(
                r#"
INSERT INTO activity (
    user_id,
    kind, status, library_id, title, scan_id, scan_item_count
)
SELECT
    $1 AS user_id,
    'scan' AS kind,
    $2 AS status,
    s.id,
    s.display_name,
    scan.id AS scan_id, scan.item_count AS scan_item_count
FROM catalog_scans scan
JOIN libraries s ON s.id = scan.library_id
WHERE scan.id = $3
"#,
            )
            .bind(user_id)
            .bind(status)
            .bind(scan)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn retire(&self, target: &LibraryTarget, key: &str) -> Result<(), CatalogError> {
        let mut tx = self.pool.begin().await?;
        check_target(&mut tx, target).await?;
        let retired = sqlx::query(
            r#"
UPDATE catalog_items
SET
    removed_at = clock_timestamp(), version_at = clock_timestamp(),
    version_artifact = $3, version_write = NULL, version_scan = NULL,
    valid_from
    = (SELECT revision + 1 FROM catalog_library_updates WHERE library_id = $1)
WHERE
    library_id = $1
    AND item_key = $2
    AND removed_at IS NULL
"#,
        )
        .bind(target.id)
        .bind(key)
        .bind(target.artifact)
        .execute(&mut *tx)
        .await?;
        if retired.rows_affected() > 0 {
            advance(&mut tx, target.id, true).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn fail(&self, scan: Uuid, error: &ApplicationError) -> Result<(), CatalogError> {
        sqlx::query(
            r#"
WITH failed AS (
    UPDATE catalog_scans
    SET
        status = 'failed', error = $2, finished_at = CURRENT_TIMESTAMP,
        retry_at = CASE
            WHEN $4 THEN CURRENT_TIMESTAMP
            ELSE SCAN_RETRY_AT(library_id, retries, $3)
        END
    WHERE
        id = $1
        AND status = 'running'
    RETURNING id, library_id, item_count
)

INSERT INTO activity (
    user_id,
    kind, status, library_id, title, summary, scan_id, scan_item_count
)
SELECT
    c.user_id,
    'scan' AS kind,
    'failed' AS status,
    s.id,
    s.display_name,
    $2 AS summary,
    failed.id AS scan_id, failed.item_count AS scan_item_count
FROM failed
JOIN libraries s ON s.id = failed.library_id
JOIN connections c ON c.id = s.connection_id
"#,
        )
        .bind(scan)
        .bind(&error.message)
        .bind(error.background_retry_seconds())
        .bind(error.code == ApplicationErrorCode::LibraryNotFound)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn record_batch(
        &self,
        target: &LibraryTarget,
        items: &[Item],
    ) -> Result<(), CatalogError> {
        let mut tx = self.pool.begin().await?;
        let user = check_target(&mut tx, target).await?;
        record_items(
            &mut tx,
            target.id,
            user,
            items,
            Observation {
                artifact: target.artifact,
                scan: None,
                activity: true,
                write: None,
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn items(
        &self,
        user_id: Uuid,
        libraries: &[Uuid],
    ) -> Result<Vec<(Uuid, Item)>, CatalogError> {
        for &library_id in libraries {
            self.require_ownership(user_id, library_id).await?;
        }
        snapshot::items(&mut *self.pool.acquire().await?, libraries, None).await
    }
}

pub(crate) async fn queue_scans(
    tx: &mut sqlx::PgConnection,
    connection: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
INSERT INTO catalog_scans (id, library_id, status)
SELECT gen_random_uuid() AS id, id AS library_id, 'queued' AS status
FROM libraries
WHERE
    connection_id = $1 AND included AND removed_at IS NULL
    AND availability = 'available'
ON CONFLICT DO NOTHING
"#,
    )
    .bind(connection)
    .execute(tx)
    .await?;
    Ok(())
}

pub(crate) async fn check_target(
    tx: &mut sqlx::PgConnection,
    target: &LibraryTarget,
) -> Result<Uuid, CatalogError> {
    sqlx::query_scalar(
        r#"
WITH provider AS (
    SELECT provider_id FROM providers WHERE artifact_id = $5
    FOR KEY SHARE
)

SELECT c.user_id
FROM libraries s
JOIN connections c ON c.id = s.connection_id
JOIN provider p ON p.provider_id = c.provider_id
WHERE
    s.id = $1
    AND s.provider_key_namespace = $2
    AND s.provider_key_value = $3
    AND c.execution_revision = $4
    AND s.included AND s.removed_at IS NULL
    AND s.availability = 'available'
    AND c.status = 'ready'
FOR NO KEY
UPDATE OF s
FOR SHARE OF c
"#,
    )
    .bind(target.id)
    .bind(&target.namespace)
    .bind(&target.key)
    .bind(target.revision)
    .bind(target.artifact)
    .fetch_optional(tx)
    .await?
    .ok_or(CatalogError::Changed)
}

async fn advance(
    tx: &mut sqlx::PgConnection,
    library_id: Uuid,
    addresses: bool,
) -> Result<i64, CatalogError> {
    Ok(sqlx::query_scalar(
        r#"
UPDATE catalog_library_updates
SET revision = revision + 1, addresses = addresses + $2
WHERE library_id = $1
RETURNING revision
"#,
    )
    .bind(library_id)
    .bind(i64::from(addresses))
    .fetch_one(tx)
    .await?)
}
