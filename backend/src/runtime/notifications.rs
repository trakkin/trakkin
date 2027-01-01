use std::collections::BTreeSet;

use sqlx::PgPool;

use crate::{
    error::ApplicationError, models::notifications::NewNotification,
    storage::notifications::NotificationStore,
};

pub(super) async fn refresh(pool: &PgPool) -> Result<(), ApplicationError> {
    let notifications = NotificationStore::new(pool.clone());
    let health = notifications.health().await?;
    let mut unresolved: BTreeSet<_> = health.unresolved.into_iter().collect();
    let mut publish = Vec::new();
    for source in health.mapping_sources {
        publish.push(NewNotification {
            id: format!("mapping-source:{}", source.id),
            user_id: None,
            kind: "health".into(),
            severity: "warning".into(),
            title: format!("Could not refresh {}", source.display_name),
            message: source.last_error,
            href: Some("/mappings/sources".into()),
        });
    }
    for source in health.provider_sources {
        publish.push(NewNotification {
            id: format!("provider-source:{}", source.id),
            user_id: None,
            kind: "health".into(),
            severity: "warning".into(),
            title: "Provider source check failed".into(),
            message: format!("{}: {}", source.repository_url, source.last_error),
            href: Some("/integrations/sources".into()),
        });
    }
    for connection in health.connections {
        publish.push(NewNotification {
            id: format!("connection:{}", connection.id),
            user_id: Some(connection.user_id),
            kind: "health".into(),
            severity: "warning".into(),
            title: format!("{} is unavailable", connection.display_name),
            message: "Check this account in Connections. Trakkin has kept your pending changes."
                .into(),
            href: Some("/integrations/connections".into()),
        });
    }
    for provider in health.providers {
        let error = provider.last_update_error;
        let version = provider.available_version;
        publish.push(NewNotification {
            id: format!("provider-available:{}", provider.provider_id),
            user_id: None,
            kind: "health".into(),
            severity: if error.is_some() { "warning" } else { "info" }.into(),
            title: format!(
                "{} {}",
                provider.metadata.name.unwrap_or(provider.provider_id),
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
    for policy in health.policies {
        publish.push(NewNotification {
            id: format!("synchronization:{}", policy.id),
            user_id: Some(policy.user_id),
            kind: "health".into(),
            severity: "warning".into(),
            title: format!("Sync failed: {}", policy.name),
            message: "Open Activity to see which changes went through before you try again.".into(),
            href: Some("/activity".into()),
        });
    }
    for review in health.reviews {
        let changes = review.changes;
        publish.push(NewNotification {
            id: format!("review:{}", review.policy_id),
            user_id: Some(review.user_id),
            kind: "health".into(),
            severity: "info".into(),
            title: format!("Review waiting: {}", review.name),
            message: format!(
                "{changes} {} for your approval. This policy won't sync until you decide.",
                if changes == 1 {
                    "change is waiting"
                } else {
                    "changes are waiting"
                }
            ),
            href: Some(format!("/synchronization?run={}", review.id)),
        });
    }
    for notification in publish {
        unresolved.remove(&notification.id);
        notifications.publish(notification).await?;
    }
    for id in unresolved {
        notifications.resolve(&id).await?;
    }
    for installation in health.installations {
        notifications
            .publish(NewNotification {
                id: format!(
                    "provider-updated:{}:{}",
                    installation.provider_id, installation.artifact_id
                ),
                user_id: None,
                kind: "provider_update".into(),
                severity: "info".into(),
                title: format!(
                    "{} updated",
                    installation
                        .metadata
                        .name
                        .unwrap_or(installation.provider_id)
                ),
                message: format!("Version {} is installed.", installation.version),
                href: Some(
                    installation
                        .metadata
                        .release_notes
                        .unwrap_or_else(|| "/integrations/providers".into()),
                ),
            })
            .await?;
    }
    Ok(())
}

#[cfg(all(test, feature = "embedded-database"))]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::{models::auth::ADMIN_ID, testing::TestDatabase};

    #[tokio::test]
    async fn a_failed_run_is_reported_until_it_completes() {
        let database = TestDatabase::create().await;
        let pool = &database.pool;
        let (policy, run) = (Uuid::new_v4(), Uuid::new_v4());
        sqlx::query(
            r#"
WITH policy AS (
    INSERT INTO sync_policies (id, user_id, enabled, name, review, request)
    VALUES ($1, $2, TRUE, 'Fixture policy', TRUE, '{}')
)

INSERT INTO sync_runs (id, user_id, policy_id, name, status, rules)
VALUES ($3, $2, $1, 'Fixture policy', 'failed', '{}')
"#,
        )
        .bind(policy)
        .bind(ADMIN_ID)
        .bind(run)
        .execute(pool)
        .await
        .unwrap();
        for (status, reported) in [("failed", true), ("completed", false)] {
            sqlx::query("UPDATE sync_runs SET status = $1")
                .bind(status)
                .execute(pool)
                .await
                .unwrap();
            refresh(pool).await.unwrap();
            let visible = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM notifications WHERE id = $1 AND resolved_at IS NULL)",
            )
            .bind(format!("synchronization:{policy}"))
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(visible, reported, "{status}");
        }
    }
}
