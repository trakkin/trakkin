use sqlx::FromRow;
use uuid::Uuid;

use super::NotificationStore;
use crate::models::providers::ProviderDisplay;

pub(crate) struct Health {
    pub mapping_sources: Vec<MappingFailure>,
    pub provider_sources: Vec<ProviderSourceFailure>,
    pub connections: Vec<UnavailableConnection>,
    pub providers: Vec<ProviderUpdate>,
    pub policies: Vec<FailedPolicy>,
    pub reviews: Vec<PendingReview>,
    pub installations: Vec<AutomaticInstallation>,
    pub unresolved: Vec<String>,
}

#[derive(FromRow)]
pub(crate) struct MappingFailure {
    pub id: String,
    pub display_name: String,
    pub last_error: String,
}

#[derive(FromRow)]
pub(crate) struct ProviderSourceFailure {
    pub id: Uuid,
    pub repository_url: String,
    pub last_error: String,
}

#[derive(FromRow)]
pub(crate) struct UnavailableConnection {
    pub id: Uuid,
    pub user_id: Uuid,
    pub display_name: String,
}

#[derive(FromRow)]
pub(crate) struct ProviderUpdate {
    pub provider_id: String,
    #[sqlx(json)]
    pub metadata: ProviderDisplay,
    pub available_version: Option<String>,
    pub last_update_error: Option<String>,
}

#[derive(FromRow)]
pub(crate) struct FailedPolicy {
    pub id: Uuid,
    pub user_id: Uuid,
    pub name: String,
}

#[derive(FromRow)]
pub(crate) struct PendingReview {
    pub id: Uuid,
    pub policy_id: Uuid,
    pub user_id: Uuid,
    pub name: String,
    pub changes: i64,
}

#[derive(FromRow)]
pub(crate) struct AutomaticInstallation {
    pub provider_id: String,
    pub artifact_id: Uuid,
    pub version: String,
    #[sqlx(json)]
    pub metadata: ProviderDisplay,
}

impl NotificationStore {
    pub(crate) async fn health(&self) -> Result<Health, sqlx::Error> {
        // Read the outstanding notices and their causes from the same snapshot.
        let mut tx = crate::storage::begin_read(&self.pool).await?;
        let mapping_sources = sqlx::query_as(
            r#"
SELECT id, display_name, last_error
FROM mapping_sources
WHERE enabled AND last_error IS NOT NULL
"#,
        )
        .fetch_all(&mut *tx)
        .await?;
        let provider_sources = sqlx::query_as(
            r#"
SELECT id, repository_url, last_error
FROM provider_sources
WHERE revoked_at IS NULL AND last_error IS NOT NULL
"#,
        )
        .fetch_all(&mut *tx)
        .await?;
        let connections = sqlx::query_as(
            r#"
SELECT c.id, c.user_id, c.display_name
FROM connections c
LEFT JOIN connection_discoveries d ON d.connection_id = c.id
WHERE
    c.status = 'unavailable' AND d.retry_at IS NULL
    AND coalesce(d.status, 'failed') NOT IN ('queued', 'running')
"#,
        )
        .fetch_all(&mut *tx)
        .await?;
        let providers = sqlx::query_as(
            r#"
SELECT
    p.provider_id,
    i.metadata,
    p.available_version,
    p.last_update_error
FROM providers p
JOIN provider_installations i ON i.artifact_id = p.artifact_id
WHERE p.available_version IS NOT NULL OR p.last_update_error IS NOT NULL
"#,
        )
        .fetch_all(&mut *tx)
        .await?;
        let policies = sqlx::query_as(
            r#"
SELECT policy.id, policy.user_id, policy.name
FROM sync_policies policy
JOIN LATERAL (
    SELECT status
    FROM sync_runs
    WHERE policy_id = policy.id
    ORDER BY created_at DESC, id DESC
    LIMIT 1
) latest ON TRUE
WHERE latest.status = 'failed'
"#,
        )
        .fetch_all(&mut *tx)
        .await?;
        let reviews = sqlx::query_as(
            r#"
SELECT
    run.id,
    policy.id AS policy_id,
    policy.user_id,
    policy.name,
    count(*) AS changes
FROM sync_runs run
JOIN sync_policies policy ON policy.id = run.policy_id
JOIN sync_writes w ON w.run_id = run.id AND w.status = 'review'
WHERE run.status = 'awaiting_review'
GROUP BY run.id, policy.id
"#,
        )
        .fetch_all(&mut *tx)
        .await?;
        let installations = sqlx::query_as(
            r#"
SELECT
    i.provider_id,
    i.artifact_id,
    i.version,
    i.metadata
FROM providers p
JOIN provider_installations i ON i.artifact_id = p.artifact_id
WHERE i.automatic
"#,
        )
        .fetch_all(&mut *tx)
        .await?;
        let unresolved = sqlx::query_scalar(
            "SELECT id FROM notifications WHERE kind = 'health' AND resolved_at IS NULL",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Health {
            mapping_sources,
            provider_sources,
            connections,
            providers,
            policies,
            reviews,
            installations,
            unresolved,
        })
    }
}
