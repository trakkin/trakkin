use super::fixtures;
use crate::{
    models::providers::ChangeProviderUpdatePolicy,
    services::providers::*,
    testing::{TestDatabase, providers},
};

#[test]
fn a_stable_installation_ignores_prereleases() {
    let releases = [AvailableProviderSnapshot {
        provider_id: "dev.trakkin.fixture".into(),
        versions: vec!["1.1.0-beta.1".into(), "1.0.1".into()],
    }];
    assert_eq!(
        latest_release(&releases, "dev.trakkin.fixture", &Version::new(1, 0, 0)),
        Some(Version::new(1, 0, 1))
    );
}

#[tokio::test]
async fn automatic_updates_need_a_publisher_and_stay_on_when_the_first_one_fails() {
    let database = TestDatabase::create().await;
    let pool = &database.pool;
    let source = Uuid::new_v4();
    providers::seed(pool, source, "fixture", b"").await;
    sqlx::query(
        r#"
UPDATE providers SET
    available_version = '0.9.0',
    available_index_digest = 'sha256:' || repeat('c', 64),
    available_discovered_at = current_timestamp
"#,
    )
    .execute(pool)
    .await
    .unwrap();
    let management = ProbedProviderRegistry::new(fixtures::registry(&database));
    let automatic = || {
        management.change_provider_update_policy(ChangeProviderUpdatePolicy {
            provider_id: format!("{source}/fixture"),
            update_policy: ProviderUpdatePolicy::Automatic,
            updated_at: OffsetDateTime::now_utc(),
        })
    };
    for publisher in [
        "UPDATE provider_installations SET publisher = 'fixture'",
        r#"
UPDATE provider_sources SET
    publisher
    = '{
        "method": "keyless",
        "issuer": "https://issuer.example",
        "identities": ["https://publisher.example/release"]
    }'
"#,
    ] {
        let rejected = automatic().await.unwrap_err();
        assert_eq!(rejected.code, ApplicationErrorCode::ProviderConflict);
        let current = management.list_providers().await.unwrap().remove(0);
        assert_eq!(current.update_policy, ProviderUpdatePolicy::Manual);
        sqlx::query(publisher).execute(pool).await.unwrap();
    }
    let provider = automatic().await.unwrap();
    assert_eq!(provider.update_policy, ProviderUpdatePolicy::Automatic);
    assert_eq!(provider.available_update.unwrap().version, "0.9.0");
    let error = provider.last_update_error.unwrap();
    assert!(error.contains("release attestations"), "{error}");
}
