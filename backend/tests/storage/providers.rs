#![cfg(feature = "embedded-database")]

use oci_client::manifest::{OCI_IMAGE_INDEX_MEDIA_TYPE, OCI_IMAGE_MEDIA_TYPE};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::tempdir;
use time::OffsetDateTime;
use trakkin::{
    error::ApplicationErrorCode,
    models::providers::{
        AvailableProviderSnapshot, ChangeProviderSourceTrust, InspectProviderRelease,
        ProviderReleaseCompatibility, RefreshProviderSource, RemoveProviderSource,
        TrustProviderSource,
    },
    services::providers::ProviderSources,
    storage::database::DatabaseRuntime,
};
use trakkin_provider_release::{
    PROVIDER_ARTIFACT_TYPE, PROVIDER_BINARY_MEDIA_TYPE, PROVIDER_METADATA_MEDIA_TYPE,
    PROVIDER_SCHEMA,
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

#[tokio::test]
async fn a_release_is_inspected_without_downloading_its_binary() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let sources = ProviderSources::new(database.pool());
    let registry = MockServer::start().await;
    Mock::given(path("/v2/"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&registry)
        .await;
    let metadata = publish(
        &registry,
        "blobs",
        None,
        PROVIDER_METADATA_MEDIA_TYPE,
        &json!({
            "schema": PROVIDER_SCHEMA,
            "id": "dev.trakkin.fixture",
            "name": "Fixture",
            "version": "0.1.0",
            "platforms": ["linux/amd64", "linux/arm64"],
            "protocol": "99.0",
        }),
    )
    .await;
    let binary = json!({
        "mediaType": PROVIDER_BINARY_MEDIA_TYPE,
        "digest": format!("sha256:{}", "a".repeat(64)),
        "size": 4096,
    });
    let manifest = publish(
        &registry,
        "manifests",
        None,
        OCI_IMAGE_MEDIA_TYPE,
        &json!({
            "schemaVersion": 2,
            "mediaType": OCI_IMAGE_MEDIA_TYPE,
            "artifactType": PROVIDER_ARTIFACT_TYPE,
            "config": {
                "mediaType": "application/vnd.oci.empty.v1+json",
                "digest": "sha256:44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a",
                "size": 2,
            },
            "layers": [metadata, binary],
        }),
    )
    .await;
    let platforms = ["amd64", "arm64"].map(|architecture| {
        let mut descriptor = manifest.clone();
        descriptor["platform"] = json!({ "os": "linux", "architecture": architecture });
        descriptor
    });
    let index = publish(
        &registry,
        "manifests",
        Some("dev.trakkin.fixture_v0.1.0"),
        OCI_IMAGE_INDEX_MEDIA_TYPE,
        &json!({
            "schemaVersion": 2,
            "mediaType": OCI_IMAGE_INDEX_MEDIA_TYPE,
            "artifactType": PROVIDER_ARTIFACT_TYPE,
            "manifests": platforms,
            "annotations": { "org.opencontainers.image.vendor": "Example" },
        }),
    )
    .await;
    let source_id = Uuid::from_u128(1);
    sources
        .trust(TrustProviderSource {
            trust_execution: false,
            source_id,
            repository_url: format!("{}/providers", registry.uri()),
            trusted_at: timestamp(1),
        })
        .await
        .unwrap();
    let release = InspectProviderRelease {
        source_id,
        provider_id: "dev.trakkin.fixture".into(),
        version: "0.1.0".into(),
    };
    let inspection = sources.inspect(release.clone()).await.unwrap();
    assert_eq!(inspection.name.as_deref(), Some("Fixture"));
    assert_eq!(inspection.distributor.as_deref(), Some("Example"));
    assert_eq!(
        inspection.compatibility,
        ProviderReleaseCompatibility::IncompatibleProtocol
    );
    assert_eq!(inspection.index_digest, index["digest"].as_str().unwrap());
    assert_eq!(inspection.binary_size, Some(4096));

    let invalid = sources
        .inspect(InspectProviderRelease {
            version: "latest".into(),
            ..release
        })
        .await
        .unwrap_err();
    assert_eq!(invalid.field_problems[0].path, "version");
    database.shutdown().await.unwrap();
}

async fn publish(
    registry: &MockServer,
    kind: &str,
    tag: Option<&str>,
    media_type: &str,
    document: &Value,
) -> Value {
    let bytes = serde_json::to_vec(document).unwrap();
    let digest = format!("sha256:{}", hex::encode(Sha256::digest(&bytes)));
    Mock::given(path(format!(
        "/v2/providers/{kind}/{}",
        tag.unwrap_or(&digest)
    )))
    .respond_with(
        ResponseTemplate::new(200)
            .insert_header("docker-content-digest", digest.as_str())
            .set_body_raw(bytes.clone(), media_type),
    )
    .mount(registry)
    .await;
    json!({ "mediaType": media_type, "digest": digest, "size": bytes.len() })
}

fn timestamp(second: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_900_000_000 + second).unwrap()
}
