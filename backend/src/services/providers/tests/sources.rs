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

#[tokio::test]
async fn restored_oci_sources_require_successful_explicit_refresh_before_activation() {
    let directory = tempfile::tempdir().unwrap();
    let (database, mut registry) = fixtures::registry(directory.path()).await;
    let pool = database.pool();
    sqlx::query("DELETE FROM provider_sources")
        .execute(&pool)
        .await
        .unwrap();
    let source_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_sources (
    id, repository_url, trusted_at, restore_quarantined, last_error
) VALUES ($1, 'https://registry.example/providers', CURRENT_TIMESTAMP, TRUE, $2)
",
    )
    .bind(source_id)
    .bind(RESTORE_REFRESH_REQUIRED)
    .execute(&pool)
    .await
    .unwrap();
    let releases = Arc::new(Releases::default());
    registry.artifact_source = releases.clone();
    let management = ProbedProviderRegistry::new(registry.clone());
    let due = OffsetDateTime::now_utc() + time::Duration::days(1);
    assert!(!management.refresh_due_source(due).await.unwrap());
    assert_eq!(releases.calls.load(Ordering::SeqCst), 0);

    let metadata = fixtures::metadata(&registry.platform);
    let digest = format!("sha256:{}", "a".repeat(64));
    let prepared = PreparedArtifact {
        artifact_id: Uuid::new_v4(),
        artifact: PulledProviderArtifact {
            metadata: serde_json::from_value(metadata.clone()).unwrap(),
            metadata_value: metadata,
            binary: b"fixture".to_vec(),
            index_digest: digest.clone(),
            manifest_digest: digest.clone(),
            metadata_digest: digest.clone(),
            binary_digest: digest,
        },
    };
    let provider_id = format!("{source_id}/dev.trakkin.fixture");
    let mut transaction = pool.begin().await.unwrap();
    let blocked = registry
        .authorize_activation(
            &mut transaction,
            source_id,
            &provider_id,
            "0.0.0",
            &prepared,
        )
        .await
        .unwrap_err();
    assert_eq!(blocked.code, ApplicationErrorCode::ProviderConflict);
    assert_eq!(blocked.message, RESTORE_REFRESH_REQUIRED);
    transaction.rollback().await.unwrap();

    let command = RefreshProviderSource {
        source_id,
        checked_at: OffsetDateTime::now_utc(),
    };
    let blocked = management
        .refresh(command.clone(), false)
        .await
        .unwrap_err();
    assert_eq!(blocked.code, ApplicationErrorCode::ProviderConflict);
    assert_eq!(registry.claim_due_source(due).await.unwrap(), None);
    releases.fail.store(true, Ordering::SeqCst);
    assert!(
        management
            .refresh_provider_source(command.clone())
            .await
            .is_err()
    );
    assert_eq!(registry.claim_due_source(due).await.unwrap(), None);
    let quarantined: bool = sqlx::query_scalar(
        "SELECT restore_quarantined FROM provider_sources WHERE id = $1
",
    )
    .bind(source_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(quarantined);

    releases.fail.store(false, Ordering::SeqCst);
    let recovered = management.refresh_provider_source(command).await.unwrap();
    assert!(recovered.last_error.is_none());
    assert_eq!(
        registry.claim_due_source(due).await.unwrap(),
        Some(source_id)
    );
    let mut transaction = pool.begin().await.unwrap();
    registry
        .authorize_activation(
            &mut transaction,
            source_id,
            &provider_id,
            "0.0.0",
            &prepared,
        )
        .await
        .unwrap();
    transaction.rollback().await.unwrap();
    database.shutdown().await.unwrap();
}
