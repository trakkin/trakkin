use std::time::Duration;

use sqlx::PgPool;
use uuid::Uuid;

use crate::{error::ApplicationError, models::operations::LibraryOperations};

const READINESS_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct OperationsStore {
    pool: PgPool,
}

impl OperationsStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn is_ready(&self) -> bool {
        tokio::time::timeout(
            READINESS_TIMEOUT,
            sqlx::query("SELECT 1").execute(&self.pool),
        )
        .await
        .is_ok_and(|result| result.is_ok())
    }

    pub async fn libraries(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<LibraryOperations>, ApplicationError> {
        Ok(sqlx::query_as(
            r#"
SELECT
    s.id AS library_id,
    s.display_name AS name,
    coalesce(origin.restore_quarantined, FALSE) AS quarantined,
    u.restore_pending,
    (extract(EPOCH FROM scan.finished_at) * 1000)::bigint AS last_complete_at,
    (extract(EPOCH FROM h.completed_through) * 1000)::bigint AS history_through,
    h.cursor IS NOT NULL AS history_pending,
    (
        SELECT history_error
        FROM catalog_scans
        WHERE library_id = s.id AND status IN ('complete', 'partial')
        ORDER BY revision DESC
        LIMIT 1
    ) AS history_error,
    (extract(EPOCH FROM work.queued) * 1000)::bigint AS oldest_queued_at,
    (extract(EPOCH FROM work.uncertain) * 1000)::bigint AS oldest_uncertain_at,
    (extract(EPOCH FROM work.retry) * 1000)::bigint AS next_retry_at,
    (extract(EPOCH FROM work.quota) * 1000)::bigint AS rate_limited_until
FROM libraries s
JOIN connections c ON s.connection_id = c.id
JOIN catalog_library_updates u ON u.library_id = s.id
LEFT JOIN providers p ON p.provider_id = c.provider_id
LEFT JOIN provider_sources origin ON origin.id = p.source_id
LEFT JOIN
    catalog_event_cursors h
    ON
        h.library_id = s.id
        AND h.connection_revision = c.execution_revision
        AND h.artifact_id = p.artifact_id
LEFT JOIN LATERAL (
    SELECT finished_at FROM catalog_scans
    WHERE library_id = s.id AND status = 'complete'
    ORDER BY revision DESC LIMIT 1
) scan ON TRUE
LEFT JOIN LATERAL (
    SELECT
        min(r.created_at) FILTER (WHERE w.status = 'queued') AS queued,
        min(r.created_at) FILTER (
            WHERE w.status IN ('uncertain', 'reading_back')
            AND w.acknowledged_at IS NULL
        ) AS uncertain,
        min(w.next_attempt_at) FILTER (
            WHERE w.status = 'queued' AND w.next_attempt_at > current_timestamp
        ) AS retry,
        max(w.next_attempt_at) FILTER (
            WHERE w.status = 'queued'
            AND w.rate_limited
            AND w.next_attempt_at > current_timestamp
        ) AS quota
    FROM sync_writes w JOIN sync_runs r ON r.id = w.run_id
    WHERE
        w.library_id = s.id
        AND w.status IN ('queued', 'uncertain', 'reading_back')
) work ON TRUE
WHERE
    c.user_id = $1
    AND s.included
    AND s.removed_at IS NULL
ORDER BY s.display_name, s.id
"#,
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?)
    }
}
