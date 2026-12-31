use sqlx::{PgPool, Row, types::Json};
use tokio::sync::watch;

use crate::{
    models::providers::ProviderDisplay,
    services::notifications::{InAppNotifier, Notice, Notifier},
};

pub(super) async fn run(pool: PgPool, mut shutdown: watch::Receiver<bool>) {
    while !*shutdown.borrow() {
        if let Err(error) = refresh(&pool).await {
            tracing::warn!(%error, "health notices could not be refreshed");
        }
        tokio::select! {
            result = shutdown.changed() => {
                if result.is_err() { return; }
            }
            _ = tokio::time::sleep(std::time::Duration::from_secs(15)) => {}
        }
    }
}

async fn refresh(pool: &PgPool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let notifier = InAppNotifier::new(pool.clone());
    let mut active = std::collections::BTreeSet::new();
    let mut publish = Vec::new();
    for row in sqlx::query(
        "SELECT id, display_name, last_error
FROM mapping_sources
WHERE enabled AND last_error IS NOT NULL
",
    )
    .fetch_all(pool)
    .await?
    {
        publish.push(Notice {
            id: format!("mapping-source:{}", row.get::<String, _>("id")),
            user_id: None,
            kind: "health".into(),
            severity: "warning".into(),
            title: format!("Could not refresh {}", row.get::<String, _>("display_name")),
            message: row.get("last_error"),
            href: Some("/mappings/sources".into()),
        });
    }
    for row in sqlx::query(
        "SELECT id, repository_url, last_error
FROM provider_sources
WHERE revoked_at IS NULL AND last_error IS NOT NULL
",
    )
    .fetch_all(pool)
    .await?
    {
        publish.push(Notice {
            id: format!("provider-source:{}", row.get::<uuid::Uuid, _>("id")),
            user_id: None,
            kind: "health".into(),
            severity: "warning".into(),
            title: "Provider source check failed".into(),
            message: format!(
                "{}: {}",
                row.get::<String, _>("repository_url"),
                row.get::<String, _>("last_error")
            ),
            href: Some("/integrations/sources".into()),
        });
    }
    for row in sqlx::query(
        "SELECT c.id, c.user_id, c.display_name
FROM connections c
LEFT JOIN connection_discoveries d ON d.connection_id = c.id
WHERE
    c.status = 'unavailable' AND d.retry_at IS NULL
    AND coalesce(d.status, 'failed') NOT IN ('queued', 'running')
",
    )
    .fetch_all(pool)
    .await?
    {
        publish.push(Notice {
            id: format!("connection:{}", row.get::<uuid::Uuid, _>("id")),
            user_id: Some(row.get("user_id")),
            kind: "health".into(),
            severity: "warning".into(),
            title: format!("{} is unavailable", row.get::<String, _>("display_name")),
            message: "Check this account in Connections. Trakkin has kept your pending changes."
                .into(),
            href: Some("/integrations/connections".into()),
        });
    }
    for row in sqlx::query(
        "SELECT
    p.provider_id,
    i.metadata,
    p.available_version,
    p.last_update_error
FROM providers p
JOIN provider_installations i ON i.artifact_id = p.artifact_id
WHERE p.available_version IS NOT NULL OR p.last_update_error IS NOT NULL
",
    )
    .fetch_all(pool)
    .await?
    {
        let Json(metadata): Json<ProviderDisplay> = row.try_get("metadata")?;
        let error: Option<String> = row.get("last_update_error");
        let version: Option<String> = row.get("available_version");
        publish.push(Notice {
            id: format!("provider-available:{}", row.get::<String, _>("provider_id")),
            user_id: None,
            kind: "health".into(),
            severity: if error.is_some() { "warning" } else { "info" }.into(),
            title: format!(
                "{} {}",
                metadata.name.unwrap_or_else(|| row.get("provider_id")),
                if error.is_some() {
                    "needs attention"
                } else {
                    "update available"
                }
            ),
            message: error.unwrap_or_else(|| {
                format!(
                    "Review version {} in Providers before installing it.",
                    version.unwrap_or_default()
                )
            }),
            href: Some("/integrations/providers".into()),
        });
    }
    for row in sqlx::query(
        "SELECT policy.id, policy.user_id, policy.name
         FROM sync_policies policy
         JOIN LATERAL (
             SELECT status
             FROM sync_runs
             WHERE policy_id = policy.id
             ORDER BY created_at DESC, id DESC
             LIMIT 1
         ) latest ON TRUE
         WHERE latest.status = 'failed'",
    )
    .fetch_all(pool)
    .await?
    {
        publish.push(Notice {
            id: format!("synchronization:{}", row.get::<uuid::Uuid, _>("id")),
            user_id: Some(row.get("user_id")),
            kind: "health".into(),
            severity: "warning".into(),
            title: format!("Sync failed: {}", row.get::<String, _>("name")),
            message: "Open Activity to see which changes went through before you try again.".into(),
            href: Some("/activity".into()),
        });
    }
    for row in sqlx::query(
        "SELECT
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
",
    )
    .fetch_all(pool)
    .await?
    {
        let changes: i64 = row.get("changes");
        publish.push(Notice {
            id: format!("review:{}", row.get::<uuid::Uuid, _>("policy_id")),
            user_id: Some(row.get("user_id")),
            kind: "health".into(),
            severity: "info".into(),
            title: format!("Review waiting: {}", row.get::<String, _>("name")),
            message: format!(
                "{changes} {} for your approval. This policy won't sync until you decide.",
                if changes == 1 {
                    "change is waiting"
                } else {
                    "changes are waiting"
                }
            ),
            href: Some(format!(
                "/synchronization?run={}",
                row.get::<uuid::Uuid, _>("id")
            )),
        });
    }
    for notice in publish {
        active.insert(notice.id.clone());
        notifier
            .publish(notice)
            .await
            .map_err(|error| error.message)?;
    }
    for row in sqlx::query(
        "SELECT id FROM notifications WHERE kind = 'health' AND resolved_at IS NULL
",
    )
    .fetch_all(pool)
    .await?
    {
        let id: String = row.get("id");
        if !active.contains(&id) {
            notifier.resolve(id).await.map_err(|error| error.message)?;
        }
    }
    for row in sqlx::query(
        "SELECT
    i.provider_id,
    i.artifact_id,
    i.version,
    i.metadata
FROM providers p
JOIN provider_installations i ON i.artifact_id = p.artifact_id
WHERE i.automatic
",
    )
    .fetch_all(pool)
    .await?
    {
        let Json(metadata): Json<ProviderDisplay> = row.try_get("metadata")?;
        notifier
            .publish(Notice {
                id: format!(
                    "provider-updated:{}:{}",
                    row.get::<String, _>("provider_id"),
                    row.get::<uuid::Uuid, _>("artifact_id")
                ),
                user_id: None,
                kind: "provider_update".into(),
                severity: "info".into(),
                title: format!(
                    "{} updated",
                    metadata.name.unwrap_or_else(|| row.get("provider_id"))
                ),
                message: format!("Version {} is installed.", row.get::<String, _>("version")),
                href: Some(
                    metadata
                        .release_notes
                        .unwrap_or_else(|| "/integrations/providers".into()),
                ),
            })
            .await
            .map_err(|error| error.message)?;
    }
    Ok(())
}

#[cfg(all(test, feature = "embedded-database"))]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::{models::auth::OWNER_ID, storage::database::DatabaseRuntime};

    #[tokio::test]
    async fn health_notices_follow_published_operation_outcomes() {
        let directory = crate::testing::prepared_directory().await;
        let database = DatabaseRuntime::start(directory.path()).await.unwrap();
        let pool = database.pool();
        let definition = Uuid::new_v4();
        let run = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO sync_policies (
             id, user_id, enabled, name, review, schedule, request
         )
         VALUES ($1, $2, TRUE, 'Fixture policy', TRUE, '{}', '{}')",
        )
        .bind(definition)
        .bind(OWNER_ID)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO sync_runs (
             id, user_id, policy_id, name, status, rules
         )
         VALUES ($1, $2, $3, 'Fixture policy', 'failed', '{}')",
        )
        .bind(run)
        .bind(OWNER_ID)
        .bind(definition)
        .execute(&pool)
        .await
        .unwrap();
        let notice = format!("synchronization:{definition}");
        let visible =
            || {
                sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM notifications WHERE id = $1 AND resolved_at IS NULL)
",
        ).bind(&notice).fetch_one(&pool)
            };
        refresh(&pool).await.unwrap();
        assert!(visible().await.unwrap());
        sqlx::query(
            "UPDATE sync_runs SET status = 'completed' WHERE id = $1
",
        )
        .bind(run)
        .execute(&pool)
        .await
        .unwrap();
        refresh(&pool).await.unwrap();
        assert!(!visible().await.unwrap());
        database.shutdown().await.unwrap();
    }
}
