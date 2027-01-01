use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::fixtures::{self, Harness};
use crate::{
    adapters::{provider_oci::ProviderReleasesFuture, sessions::ProcessSessionRegistry},
    models::{
        auth::OWNER_ID,
        providers::{ChangeProviderSourceTrust, ProviderSourceChecks},
    },
    services::providers::*,
    testing::{TestDatabase, connections, providers},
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
async fn each_trusted_source_is_checked_on_its_own_schedule() {
    let database = TestDatabase::create().await;
    let mut registry = fixtures::registry(&database);
    registry.artifact_source = Arc::new(Releases::default());
    providers::seed_source(&database.pool, Uuid::new_v4()).await;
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
}

#[tokio::test]
async fn a_restored_source_stays_blocked_until_someone_refreshes_it() {
    let database = TestDatabase::create().await;
    let pool = &database.pool;
    let mut registry = fixtures::registry(&database);
    let source_id = Uuid::new_v4();
    sqlx::query(
        r#"
INSERT INTO provider_sources (
    id, repository_url, trusted_at, restore_quarantined, last_error
) VALUES ($1, 'https://registry.example/providers', current_timestamp, TRUE, $2)
"#,
    )
    .bind(source_id)
    .bind(RESTORE_REFRESH_REQUIRED)
    .execute(pool)
    .await
    .unwrap();
    let releases = Arc::new(Releases::default());
    registry.artifact_source = releases.clone();
    let management = ProbedProviderRegistry::new(registry.clone());
    let due = OffsetDateTime::now_utc() + time::Duration::days(1);
    assert!(!management.refresh_due_source(due).await.unwrap());
    assert_eq!(releases.calls.load(Ordering::SeqCst), 0);

    let mut transaction = pool.begin().await.unwrap();
    let blocked = registry
        .authorize_source(&mut transaction, source_id)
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
    let quarantined =
        sqlx::query_scalar::<_, bool>("SELECT restore_quarantined FROM provider_sources")
            .fetch_one(pool)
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
        .authorize_source(&mut transaction, source_id)
        .await
        .unwrap();
    transaction.rollback().await.unwrap();
}

#[tokio::test]
async fn a_revoked_source_stops_its_providers_but_keeps_them_installed() {
    let harness = Harness::start().await;
    let digest = harness.publish("1.0.0");
    harness.install("1.0.0", &digest).await;
    let (pool, provider) = (&harness.database.pool, harness.provider_id.as_str());
    let connection = Uuid::new_v4();
    connections::seed(pool, OWNER_ID, connection, provider, "ready").await;
    let [first, second] = [(), ()].map(|()| ProcessSessionRegistry::<()>::for_scope(pool.clone()));
    let assert_usable = async |usable| {
        for sessions in [&first, &second] {
            let artifact = sessions.active_artifact(provider).await.unwrap();
            assert_eq!(artifact.is_some(), usable);
        }
        assert_eq!(harness.registry.resolve(provider).await.is_ok(), usable);
        assert_eq!(harness.copies(), 1);
    };
    let trust = async |trusted| {
        let change = harness
            .management
            .change_provider_source_trust(ChangeProviderSourceTrust {
                source_id: harness.source_id,
                trusted,
                changed_at: OffsetDateTime::now_utc(),
            });
        assert_eq!(change.await.unwrap().revoked_at.is_none(), trusted);
    };
    assert_usable(true).await;
    trust(false).await;
    assert_usable(false).await;
    let refresh = RefreshProviderSource {
        source_id: harness.source_id,
        checked_at: OffsetDateTime::now_utc(),
    };
    let listed = harness.management.refresh_provider_source(refresh);
    let listed = listed.await.unwrap();
    assert_eq!(listed.available_providers[0].provider_id, provider);
    assert!(listed.revoked_at.is_some());
    assert_usable(false).await;
    let status = sqlx::query_scalar::<_, String>("SELECT status FROM connections")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(status, "ready");
    trust(true).await;
    assert_usable(true).await;
}
