use std::time::Duration;

use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::error::ApplicationError;

#[derive(Clone)]
pub struct OperationsService {
    pool: PgPool,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Current library health in one workspace.")]
pub struct Operations {
    #[doc = "Identifies the mapping rules and records used for synchronization. Edits to notes alone do not change this revision."]
    pub mapping_revision: String,
    pub libraries: Vec<LibraryOperations>,
}

#[derive(Serialize, sqlx::FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Scan and delivery status for one library. All times are Unix milliseconds."
)]
pub struct LibraryOperations {
    pub source_id: Uuid,
    pub name: String,
    #[doc = "The active deployment number for the provider."]
    pub provider_generation: Option<i64>,
    #[doc = "The provider source still needs verification after a restore."]
    pub quarantined: bool,
    #[doc = "Trakkin needs a fresh observation of this library after a restore."]
    pub restore_pending: bool,
    #[doc = "When the last complete item scan finished."]
    pub last_complete_at: Option<i64>,
    #[doc = "The point through which Trakkin has finished reading history."]
    pub history_through: Option<i64>,
    #[doc = "Another page of history remains to be read."]
    pub history_pending: bool,
    pub history_error: Option<String>,
    pub oldest_queued_at: Option<i64>,
    #[doc = "Creation time of the oldest run with an unacknowledged write awaiting confirmation."]
    pub oldest_uncertain_at: Option<i64>,
    #[doc = "Earliest scheduled retry for a queued write."]
    pub next_retry_at: Option<i64>,
    pub rate_limited_until: Option<i64>,
}

impl OperationsService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn is_ready(&self) -> bool {
        tokio::time::timeout(
            Duration::from_secs(2),
            sqlx::query("SELECT 1").execute(&self.pool),
        )
        .await
        .is_ok_and(|result| result.is_ok())
    }

    pub async fn libraries(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<LibraryOperations>, ApplicationError> {
        sqlx::query_as(
            r#"
SELECT
    s.id AS source_id,
    s.display_name AS name,
    d.generation AS provider_generation,
    coalesce(p.restore_quarantined, FALSE) AS quarantined,
    u.restore_pending,
    (extract(EPOCH FROM scan.finished_at) * 1000)::bigint AS last_complete_at,
    (extract(EPOCH FROM h.completed_through) * 1000)::bigint AS history_through,
    h.cursor IS NOT NULL AS history_pending,
    (
        SELECT history_error
        FROM catalog_scans
        WHERE source_id = s.id AND status IN ('complete', 'partial')
        ORDER BY revision DESC
        LIMIT 1
    ) AS history_error,
    (extract(EPOCH FROM work.queued) * 1000)::bigint AS oldest_queued_at,
    (extract(EPOCH FROM work.uncertain) * 1000)::bigint AS oldest_uncertain_at,
    (extract(EPOCH FROM work.retry) * 1000)::bigint AS next_retry_at,
    (extract(EPOCH FROM work.quota) * 1000)::bigint AS rate_limited_until
FROM sources s
JOIN connections c ON s.connection_id = c.id
JOIN catalog_source_updates u ON u.source_id = s.id
LEFT JOIN provider_deployments d ON d.provider_id = c.provider_id
LEFT JOIN provider_installations i ON i.artifact_id = d.artifact_id
LEFT JOIN provider_sources p ON p.id = i.source_id
LEFT JOIN
    catalog_event_cursors h
    ON
        h.source_id = s.id
        AND h.connection_revision = c.execution_revision
        AND h.deployment_generation = d.generation
LEFT JOIN LATERAL (
    SELECT finished_at FROM catalog_scans
    WHERE source_id = s.id AND status = 'complete'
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
        w.source_id = s.id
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
        .await
        .map_err(|error| {
            tracing::error!(%user_id, sqlstate = ?error.as_database_error().and_then(|e| e.code()), "failed to load library operations");
            ApplicationError::internal("Library operations unavailable")
        })
    }
}
