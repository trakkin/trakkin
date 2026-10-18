use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::fixtures;
use crate::{
    adapters::provider_oci::ProviderReleasesFuture, models::providers::ProviderSourceChecks,
    services::providers::*,
};

#[derive(Default)]
struct Releases {
    calls: AtomicUsize,
    fail: AtomicBool,
}

impl ProviderArtifactSource for Releases {
    fn list_releases<'a>(
        &'a self,
        _source: &'a ProviderSourceSnapshot,
    ) -> ProviderReleasesFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail.load(Ordering::SeqCst) {
                return Err(ApplicationError::internal("fixture repository unavailable"));
            }
            Ok(Vec::new())
        })
    }
}

#[tokio::test]
async fn each_trusted_provider_source_checks_on_its_own_schedule() {
    let directory = tempfile::tempdir().unwrap();
    let (database, mut registry) = fixtures::registry(directory.path()).await;
    registry.artifact_source = Arc::new(Releases::default());
    let manager = ProbedProviderRegistry::new(registry.clone());
    let now = OffsetDateTime::now_utc();
    let after = |minutes| now + time::Duration::minutes(minutes);
    let default = registry.sources().await.unwrap().pop().unwrap();
    assert_eq!(default.checks, Default::default());
    assert!(manager.refresh_due_source(now).await.unwrap());
    let create = |trusted| TrustProviderSource {
        source_id: Uuid::new_v4(),
        repository_url: format!("https://registry.example/{trusted}"),
        trusted_at: now,
        trust_execution: trusted,
        publisher: None,
        checks: ProviderSourceChecks {
            enabled: true,
            interval_minutes: 15,
        },
    };
    let short = manager.trust_provider_source(create(true)).await.unwrap();
    let revoked = manager.trust_provider_source(create(false)).await.unwrap();
    assert!(!manager.refresh_due_source(after(14)).await.unwrap());
    let (first, second) = tokio::join!(
        manager.refresh_due_source(after(15)),
        manager.refresh_due_source(after(15))
    );
    assert_ne!(first.unwrap(), second.unwrap());
    let configure = |enabled, interval_minutes| ChangeProviderSourceChecks {
        source_id: short.id,
        checks: ProviderSourceChecks {
            enabled,
            interval_minutes,
        },
    };
    assert!(
        manager
            .change_provider_source_checks(configure(true, 0))
            .await
            .is_err()
    );
    manager
        .change_provider_source_checks(configure(false, 20))
        .await
        .unwrap();
    assert!(!manager.refresh_due_source(after(359)).await.unwrap());
    assert!(manager.refresh_due_source(after(360)).await.unwrap());
    assert!(!manager.refresh_due_source(after(360)).await.unwrap());
    assert_eq!(
        registry
            .listed_source(revoked.id)
            .await
            .unwrap()
            .snapshot()
            .last_checked_at,
        revoked.last_checked_at
    );
    let manual = manager
        .refresh_provider_source(RefreshProviderSource {
            source_id: short.id,
            checked_at: after(361),
        })
        .await
        .unwrap();
    assert!(!manual.checks.enabled);
    assert_eq!(manual.checks.interval_minutes, 20);
    manager
        .change_provider_source_checks(configure(true, 20))
        .await
        .unwrap();
    assert!(!manager.refresh_due_source(after(380)).await.unwrap());
    assert!(manager.refresh_due_source(after(381)).await.unwrap());
    database.shutdown().await.unwrap();
}
