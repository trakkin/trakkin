use std::time::Duration;

use semver::Version;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::watch;
use utoipa::ToSchema;

use super::{InstanceService, VERSION};
use crate::{
    error::ApplicationError, models::notifications::NewNotification, storage::instance,
    storage::notifications::NotificationStore,
};

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Latest published Trakkin version and its comparison with the running server."
)]
pub(crate) struct Release {
    pub(super) version: String,
    pub(super) update_available: bool,
}

#[derive(Deserialize)]
struct PublishedRelease {
    tag_name: String,
}

impl Release {
    pub(super) fn from_version(version: &str) -> Result<Self, ApplicationError> {
        Self::compare(
            version,
            &Version::parse(VERSION).expect("Cargo package version"),
        )
    }

    fn compare(version: &str, current: &Version) -> Result<Self, ApplicationError> {
        let latest = Version::parse(version).map_err(|_| check_failed())?;
        Ok(Self {
            version: latest.to_string(),
            update_available: latest.cmp_precedence(current).is_gt(),
        })
    }
}

impl InstanceService {
    pub(crate) async fn check_release(&self) -> Result<Release, ApplicationError> {
        let _guard = self.release_check.lock().await;
        let result = fetch_release().await;
        save_check(&self.pool, result.as_ref().ok()).await?;
        result
    }

    async fn refresh_release_notification(&self) -> Result<(), ApplicationError> {
        if let Some(version) = instance::release_version(&self.pool).await? {
            let release = Release::from_version(&version)?;
            notify(&self.pool, &release).await?;
        }
        Ok(())
    }

    pub(crate) async fn check_releases(&self, mut shutdown: watch::Receiver<bool>) {
        let mut changes = self.preferences.subscribe();
        if let Err(error) = self.refresh_release_notification().await {
            tracing::warn!(%error, "refreshing the release notification failed");
        }
        while !*shutdown.borrow() {
            let interval = changes.borrow_and_update().update_interval;
            let delay = if let Some(interval) = interval {
                match instance::last_check(&self.pool).await {
                    Ok(Some(last)) => (last.unix_timestamp() + interval
                        - OffsetDateTime::now_utc().unix_timestamp())
                    .max(0) as u64,
                    Ok(None) => 0,
                    Err(error) => {
                        tracing::warn!(%error, "loading the last update check failed");
                        60
                    }
                }
            } else {
                0
            };
            tokio::select! {
                _ = shutdown.wait_for(|stopped| *stopped) => return,
                _ = changes.changed() => continue,
                _ = tokio::time::sleep(Duration::from_secs(delay)), if interval.is_some() => {}
            }
            if let Err(error) = self.check_release().await {
                tracing::warn!(%error, "application update check failed");
            }
            tokio::select! {
                _ = shutdown.wait_for(|stopped| *stopped) => return,
                _ = changes.changed() => {},
                _ = tokio::time::sleep(Duration::from_secs(5)) => {}
            }
        }
    }
}

fn check_failed() -> ApplicationError {
    ApplicationError::internal("Could not check GitHub for a public Trakkin release")
}

async fn fetch_release() -> Result<Release, ApplicationError> {
    let response = reqwest::Client::builder()
        .user_agent(concat!("Trakkin/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|_| check_failed())?
        .get("https://api.github.com/repos/trakkin/trakkin/releases/latest")
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| check_failed())?;
    let bytes = response.bytes().await.map_err(|_| check_failed())?;
    parse_release(
        &bytes,
        &Version::parse(VERSION).expect("Cargo package version"),
    )
}

fn parse_release(bytes: &[u8], current: &Version) -> Result<Release, ApplicationError> {
    let release: PublishedRelease = serde_json::from_slice(bytes).map_err(|_| check_failed())?;
    let tag = release
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&release.tag_name);
    Release::compare(tag, current)
}

async fn save_check(pool: &PgPool, release: Option<&Release>) -> Result<(), ApplicationError> {
    instance::save_check(pool, release.map(|r| r.version.as_str())).await?;
    if let Some(release) = release {
        notify(pool, release).await?;
    }
    Ok(())
}

async fn notify(pool: &PgPool, release: &Release) -> Result<(), ApplicationError> {
    let notifications = NotificationStore::new(pool.clone());
    let id = "trakkin-release".to_owned();
    if !release.update_available {
        return notifications.resolve(&id).await;
    }
    notifications
        .publish(NewNotification {
            id,
            user_id: None,
            kind: "application_update".into(),
            severity: "info".into(),
            title: "Trakkin update available".into(),
            message: format!("View the release notes for version {}.", release.version),
            href: Some("https://github.com/trakkin/trakkin/releases/latest".into()),
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "embedded-database")]
    use crate::{models::auth::User, testing::TestDatabase};

    #[test]
    fn release_checks_use_version_precedence_and_reject_unknown_tags() {
        let current = Version::new(1, 9, 0);
        let latest = parse_release(br#"{"tag_name":"v1.10.0"}"#, &current).unwrap();
        assert!(latest.update_available);
        assert_eq!(latest.version, "1.10.0");
        assert!(
            !parse_release(br#"{"tag_name":"1.9.0+build"}"#, &current)
                .unwrap()
                .update_available
        );
        assert!(parse_release(br#"{"tag_name":"nightly"}"#, &current).is_err());
    }

    #[cfg(feature = "embedded-database")]
    #[tokio::test]
    async fn release_checks_preserve_dismissals_and_resolve_after_an_upgrade() {
        let database = TestDatabase::create().await;
        let pool = database.pool.clone();
        let notifications = NotificationStore::new(pool.clone());
        let admin = User::shared();
        let release = Release {
            version: "2.0.0".into(),
            update_available: true,
        };
        save_check(&pool, Some(&release)).await.unwrap();
        assert_eq!(
            notifications.notifications(&admin).await.unwrap()[0].id,
            "trakkin-release"
        );
        let member = User {
            admin: false,
            ..admin.clone()
        };
        assert!(
            notifications
                .notifications(&member)
                .await
                .unwrap()
                .is_empty()
        );
        notifications.clear(&admin).await.unwrap();
        save_check(&pool, None).await.unwrap();
        save_check(&pool, Some(&release)).await.unwrap();
        assert!(
            notifications
                .notifications(&admin)
                .await
                .unwrap()
                .is_empty()
        );
        let mut release = Release {
            version: "2.1.0".into(),
            update_available: true,
        };
        save_check(&pool, Some(&release)).await.unwrap();
        let items = notifications.notifications(&admin).await.unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].message.contains("2.1.0"));
        release.update_available = false;
        save_check(&pool, Some(&release)).await.unwrap();
        assert!(
            notifications.notifications(&admin).await.unwrap()[0]
                .resolved_at
                .is_some()
        );
    }
}
