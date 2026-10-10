#![cfg(feature = "embedded-database")]

use serde_json::json;
use tempfile::tempdir;
use time::OffsetDateTime;
use trakkin::{
    error::ApplicationErrorCode,
    models::providers::{
        AvailableProviderSnapshot, ChangeProviderSourceTrust, RefreshProviderSource,
        RemoveProviderSource, TrustProviderSource,
    },
    services::providers::ProviderSources,
    storage::database::DatabaseRuntime,
};
use uuid::Uuid;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

#[tokio::test]
async fn sources_list_their_releases_until_they_are_removed() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let sources = ProviderSources::new(database.pool());
    let registry = MockServer::start().await;
    Mock::given(path("/v2/"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&registry)
        .await;
    let releases = Mock::given(path("/v2/providers/tags/list"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "name": "providers",
            "tags": ["dev.trakkin.fixture_v0.0.1", "dev.trakkin.fixture_v0.1.0", "latest"],
        })))
        .mount_as_scoped(&registry)
        .await;
    let source_id = Uuid::from_u128(1);
    let command = TrustProviderSource {
        trust_execution: false,
        source_id,
        repository_url: format!("{}/providers", registry.uri()),
        trusted_at: timestamp(1),
    };
    let added = sources.trust(command.clone()).await.unwrap();
    let available = vec![AvailableProviderSnapshot {
        provider_id: "dev.trakkin.fixture".into(),
        versions: vec!["0.1.0".into(), "0.0.1".into()],
    }];
    assert_eq!(added.available_providers, available);
    assert_eq!(added.revoked_at, Some(timestamp(1)));
    let duplicate = sources
        .trust(TrustProviderSource {
            source_id: Uuid::from_u128(2),
            ..command
        })
        .await
        .unwrap_err();
    assert_eq!(duplicate.code, ApplicationErrorCode::ProviderConflict);

    let trusted = sources
        .change_trust(ChangeProviderSourceTrust {
            source_id,
            trusted: true,
            changed_at: timestamp(2),
        })
        .await
        .unwrap();
    assert!(trusted.revoked_at.is_none());

    drop(releases);
    let refresh = RefreshProviderSource {
        source_id,
        checked_at: timestamp(3),
    };
    assert!(sources.refresh(refresh).await.is_err());
    let listed = sources.list().await.unwrap();
    let source = listed.iter().find(|source| source.id == source_id).unwrap();
    assert_eq!(source.available_providers, available);
    assert_eq!(source.last_checked_at, Some(timestamp(3)));
    assert!(source.last_error.is_some());

    let remove = RemoveProviderSource { source_id };
    sources.remove(remove.clone()).await.unwrap();
    let missing = sources.remove(remove).await.unwrap_err();
    assert_eq!(missing.code, ApplicationErrorCode::ProviderNotFound);
    database.shutdown().await.unwrap();
}

fn timestamp(second: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_900_000_000 + second).unwrap()
}
