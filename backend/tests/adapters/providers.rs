#![cfg(all(feature = "embedded-database", unix))]

#[path = "../support/native_oci.rs"]
mod native_publisher;

use std::{collections::BTreeMap, path::PathBuf};

use serde::Deserialize;
use sigstore_verify::{
    crypto::KeyPair,
    types::{PayloadBytes, pae},
};
use tempfile::tempdir;
use time::OffsetDateTime;
use trakkin::{
    adapters::{
        contract::{
            AdapterAssetOwner, AdapterConfiguration, AdapterKey, AdapterLauncher,
            AdapterRetirement, AdapterSecret, AdapterSession, AdapterSetting, LaunchAdapter,
            ReadAdapterAsset,
        },
        provider::AdapterProcessLauncher,
    },
    models::{
        providers::{
            ChangeProviderRelease, ChangeProviderUpdatePolicy, InspectProviderRelease,
            InstallProvider, ProviderPublisher, ProviderRegistryApi, ProviderUpdatePolicy,
            RefreshProviderSource, TrustProviderSource,
        },
        value::ScalarValue,
    },
    services::providers::{PostgresProviderRegistry, ProbedProviderRegistry},
    storage::database::DatabaseRuntime,
};
use trakkin_provider_sdk::library::item_result::Outcome;
use uuid::Uuid;

const SOURCE_ID: Uuid = Uuid::from_u128(1);

#[derive(Deserialize)]
struct NativeProvider {
    id: String,
    version: Option<String>,
    executable: Option<PathBuf>,
    index_digest: Option<String>,
    probe: Option<NativeProbe>,
}

#[derive(Deserialize)]
struct NativeProbe {
    settings: BTreeMap<String, String>,
    secrets: BTreeMap<String, String>,
    expect_artwork: bool,
    expected_title: Option<String>,
    #[serde(default)]
    unavailable: bool,
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires a disposable OCI registry and configured native provider binaries"]
async fn real_native_providers_install_and_launch_with_minimal_metadata() {
    let repository = std::env::var("TRAKKIN_APP_TEST_PROVIDER_MUTATION_REPOSITORY_URL").unwrap();
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let registry = PostgresProviderRegistry::new(
        database.pool(),
        directory.path().join("providers"),
        directory.path().join("runtime"),
    );
    registry.reconcile().await.unwrap();
    let management = ProbedProviderRegistry::new(registry.clone());
    management
        .trust_provider_source(TrustProviderSource {
            checks: Default::default(),
            trust_execution: true,
            publisher: None,
            source_id: SOURCE_ID,
            repository_url: repository.clone(),
            trusted_at: timestamp(1),
        })
        .await
        .unwrap();
    let providers: Vec<NativeProvider> = serde_json::from_str(
        &std::env::var("TRAKKIN_APP_TEST_NATIVE_PROVIDERS")
            .expect("set TRAKKIN_APP_TEST_NATIVE_PROVIDERS to a JSON array of id/executable pairs"),
    )
    .unwrap();
    assert!(
        !providers.is_empty(),
        "configure at least one native provider"
    );
    for (index, provider) in providers.into_iter().enumerate() {
        let version = provider.version.as_deref().unwrap_or("0.0.0");
        let published = match provider.executable {
            Some(executable) => {
                native_publisher::NativePublisher::for_provider(
                    &repository,
                    &executable,
                    &provider.id,
                )
                .await
            }
            None => {
                assert!(provider.index_digest.is_some());
                native_publisher::NativePublisher {
                    provider_id: format!("{SOURCE_ID}/{}", provider.id),
                }
            }
        };
        let discovered = management
            .refresh_provider_source(RefreshProviderSource {
                source_id: SOURCE_ID,
                checked_at: OffsetDateTime::now_utc(),
            })
            .await
            .unwrap();
        assert!(
            discovered
                .available_providers
                .iter()
                .any(|available| available.provider_id == published.provider_id)
        );
        let inspection = management
            .inspect_provider_release(InspectProviderRelease {
                source_id: SOURCE_ID,
                provider_id: published.provider_id.clone(),
                version: version.into(),
            })
            .await
            .unwrap();
        if let Some(digest) = provider.index_digest {
            assert_eq!(digest, inspection.index_digest);
        }
        let installed = management
            .install_provider(InstallProvider {
                artifact_id: Uuid::from_u128(index as u128 + 10),
                source_id: SOURCE_ID,
                provider_id: published.provider_id.clone(),
                version: version.into(),
                index_digest: inspection.index_digest.clone(),
                update_policy: ProviderUpdatePolicy::Manual,
                installed_at: timestamp(2),
            })
            .await
            .unwrap();
        assert_eq!(installed.provider_id, published.provider_id);
        let launcher = AdapterProcessLauncher::new(registry.clone());
        let mut session = launcher
            .launch(LaunchAdapter {
                provider_id: installed.provider_id,
                process_instance_id: format!("minimal-{}", provider.id),
            })
            .await
            .unwrap();
        if let Some(probe) = provider.probe {
            let configuration = AdapterConfiguration {
                settings: probe
                    .settings
                    .into_iter()
                    .map(|(key, value)| AdapterSetting {
                        key,
                        value: ScalarValue::Text(value),
                    })
                    .collect(),
                credentials: trakkin_provider_sdk::control::model::Secrets {
                    revision: 0,
                    values: probe
                        .secrets
                        .into_iter()
                        .map(|(key, value)| AdapterSecret {
                            key,
                            value: value.into_bytes(),
                        })
                        .collect(),
                },
            };
            tokio::spawn(
                session
                    .take_session()
                    .serve_in_memory(configuration.credentials.clone()),
            );
            let opened = session
                .open_connection(configuration)
                .await
                .unwrap()
                .unwrap();
            let sources = session.discover_sources().await.unwrap().unwrap();
            let source = &sources.sources.first().expect("probe source").key;
            session
                .library_client()
                .describe(source.clone(), "packaged-native-probe")
                .await
                .unwrap();
            if let Some(title) = probe.expected_title {
                let mut client = session.library_client();
                let page = client
                    .list_items(source.clone(), "catalog", None, 10)
                    .await
                    .unwrap();
                assert!(page.complete);
                assert_eq!(page.items.len(), 1);
                assert_eq!(page.items[0].title, title);
                if probe.unavailable {
                    let key = page.items[0].key.clone();
                    let items = client
                        .get_items(source.clone(), "readback", vec![key.clone()])
                        .await
                        .unwrap();
                    assert_eq!(items.items.len(), 1);
                    assert_eq!(items.items[0].key, key);
                    assert!(matches!(
                        items.items[0].outcome,
                        Some(Outcome::Unavailable(_))
                    ));
                }
            }
            if probe.expect_artwork {
                let asset = &opened
                    .artwork
                    .first()
                    .expect("advertised connection artwork")
                    .key;
                let read = session
                    .read_asset(ReadAdapterAsset {
                        owner: AdapterAssetOwner::Connection,
                        asset_key: AdapterKey {
                            namespace: asset.namespace.clone(),
                            value: asset.value.clone(),
                        },
                        maximum_bytes: 1024,
                        allowed_content_types: vec!["image/png".into()],
                    })
                    .await
                    .unwrap()
                    .unwrap();
                assert!(read.content.starts_with(b"\x89PNG\r\n\x1a\n"));
            }
        }
        assert_eq!(session.retire().await.unwrap(), AdapterRetirement::Graceful);
    }
    database.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires a disposable loopback registry and release fixtures for 0.0.0 and 0.0.1"]
async fn signed_installation_and_automatic_replacement() {
    let repo = std::env::var("TRAKKIN_APP_TEST_PROVIDER_MUTATION_REPOSITORY_URL").unwrap();
    let repository = repo.strip_prefix("http://127.0.0.1:").unwrap();
    let repository = format!("127.0.0.1:{repository}");
    let signer = KeyPair::generate_ecdsa_p256().unwrap();
    let fixtures = PathBuf::from(std::env::var_os("TRAKKIN_APP_TEST_RELEASE_FIXTURES").unwrap());
    let publish = |provider: &str, version: &str, executable: &str| {
        native_publisher::NativePublisher::version(
            &repo,
            &fixtures.join(executable),
            provider,
            version,
        );
        native_publisher::oras(
            None,
            &[
                "resolve",
                "--plain-http",
                &format!("{repository}:{provider}_v{version}"),
            ],
        )
    };
    let sign = |digest: &str| {
        let media = "application/vnd.in-toto+json";
        let payload=serde_json::to_vec(&serde_json::json!({
            "_type":"https://in-toto.io/Statement/v1",
            "predicateType":"https://slsa.dev/provenance/v1",
            "subject":[{"name":repository,"digest":{"sha256":digest.strip_prefix("sha256:").unwrap()}}],
            "predicate":{}
        })).unwrap();
        let bundle = serde_json::json!({
            "mediaType":"application/vnd.dev.sigstore.bundle.v0.3+json",
            "verificationMaterial":{"publicKey":{"hint":"fixture"}},
            "dsseEnvelope":{"payloadType":media,"payload":PayloadBytes::from_bytes(&payload),
                "signatures":[{"sig":signer.sign(&pae(media,&payload)).unwrap()}]}
        });
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("bundle.json"), bundle.to_string()).unwrap();
        native_publisher::oras(
            Some(dir.path()),
            &[
                "attach",
                "--plain-http",
                "--artifact-type",
                "application/vnd.dev.sigstore.bundle.v0.3+json",
                &format!("{repository}@{digest}"),
                "bundle.json:application/vnd.dev.sigstore.bundle.v0.3+json",
            ],
        );
    };
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let registry = PostgresProviderRegistry::new(
        database.pool(),
        directory.path().join("providers"),
        directory.path().join("runtime"),
    );
    registry.reconcile().await.unwrap();
    let manager = ProbedProviderRegistry::new(registry.clone());
    let id = format!("{SOURCE_ID}/example.release");
    let digest = publish("example.release", "0.0.0", "0.0.0");
    manager
        .trust_provider_source(TrustProviderSource {
            checks: Default::default(),
            trust_execution: true,
            publisher: Some(ProviderPublisher::PublicKey {
                pem: signer.public_key_der().unwrap().to_pem(),
            }),
            source_id: SOURCE_ID,
            repository_url: repo.clone(),
            trusted_at: timestamp(1),
        })
        .await
        .unwrap();
    let command = InstallProvider {
        artifact_id: Uuid::from_u128(11),
        source_id: SOURCE_ID,
        provider_id: id.clone(),
        version: "0.0.0".to_owned(),
        index_digest: digest.clone(),
        update_policy: ProviderUpdatePolicy::Manual,
        installed_at: timestamp(2),
    };
    assert!(manager.install_provider(command.clone()).await.is_err());
    let other = publish("example.second", "0.0.0", "0.0.0");
    let inspect_other = || {
        manager.inspect_provider_release(InspectProviderRelease {
            source_id: SOURCE_ID,
            provider_id: format!("{SOURCE_ID}/example.second"),
            version: "0.0.0".into(),
        })
    };
    assert!(inspect_other().await.unwrap().verification_error.is_some());
    sign(&other);
    let inspected = inspect_other().await.unwrap();
    assert!(inspected.verification_error.is_none());
    assert!(inspected.publisher.is_some());
    assert!(
        manager
            .install_provider(InstallProvider {
                index_digest: other,
                ..command.clone()
            })
            .await
            .is_err()
    );
    assert!(manager.list_providers().await.unwrap().is_empty());
    sign(&digest);
    let installed = manager
        .install_provider(InstallProvider {
            update_policy: ProviderUpdatePolicy::Automatic,
            ..command
        })
        .await
        .unwrap();
    assert!(
        installed
            .publisher
            .unwrap()
            .starts_with("Public key SHA-256:")
    );
    let refresh = || {
        manager.refresh_provider_source(RefreshProviderSource {
            source_id: SOURCE_ID,
            checked_at: OffsetDateTime::now_utc(),
        })
    };
    let rebuild = publish("example.release", "0.0.0", "0.0.1");
    sign(&rebuild);
    refresh().await.unwrap();
    let same_version = manager.list_providers().await.unwrap().remove(0);
    assert_eq!(same_version.index_digest, digest);
    assert_eq!(same_version.available_update.unwrap().index_digest, rebuild);
    assert!(same_version.last_update_error.is_some());
    let broken = publish("example.release", "0.0.1", "0.0.0");
    sign(&broken);
    refresh().await.unwrap();
    let failed = manager.list_providers().await.unwrap().remove(0);
    assert_eq!(failed.index_digest, digest);
    assert_eq!(failed.available_update.unwrap().index_digest, broken);
    assert!(failed.last_update_error.is_some());
    let next = publish("example.release", "0.0.1", "0.0.1");
    refresh().await.unwrap();
    let withheld = manager.list_providers().await.unwrap().remove(0);
    assert_eq!(withheld.index_digest, digest);
    assert!(withheld.last_update_error.is_some());
    let policy = |update_policy| {
        manager.change_provider_update_policy(ChangeProviderUpdatePolicy {
            provider_id: id.clone(),
            update_policy,
            updated_at: OffsetDateTime::now_utc(),
        })
    };
    policy(ProviderUpdatePolicy::Pinned).await.unwrap();
    sign(&next);
    registry.reconcile().await.unwrap();
    refresh().await.unwrap();
    let pinned = manager.list_providers().await.unwrap().remove(0);
    assert_eq!(pinned.index_digest, digest);
    assert_eq!(pinned.available_update.unwrap().index_digest, next);
    let change = |artifact_id, version: &str, index_digest: &str| {
        manager.change_provider_release(ChangeProviderRelease {
            provider_id: id.clone(),
            artifact_id: Uuid::from_u128(artifact_id),
            version: version.into(),
            index_digest: index_digest.into(),
            changed_at: OffsetDateTime::now_utc(),
        })
    };
    let blocked = change(12, "0.0.1", &next).await.unwrap_err();
    assert!(blocked.message.contains("Unpin"));
    let updated = policy(ProviderUpdatePolicy::Automatic).await.unwrap();
    assert_eq!(
        updated.index_digest, next,
        "{:?}",
        updated.last_update_error
    );
    let unsigned = publish("example.release", "0.0.0-rc.1", "0.0.0");
    let refused = change(13, "0.0.0-rc.1", &unsigned).await.unwrap_err();
    assert!(refused.message.contains("attestation"));
    let restored = change(14, "0.0.0", &digest).await.unwrap();
    assert_eq!(restored.index_digest, digest);
    assert_eq!(restored.update_policy, ProviderUpdatePolicy::Manual);
    refresh().await.unwrap();
    assert_eq!(
        manager.list_providers().await.unwrap()[0].index_digest,
        digest
    );
    let history = manager.provider_history(id.clone()).await.unwrap();
    assert_eq!(
        history
            .iter()
            .map(|installation| (installation.version.as_str(), installation.automatic))
            .collect::<Vec<_>>(),
        [("0.0.0", false), ("0.0.1", true), ("0.0.0", false)]
    );
    assert!(history.iter().all(|item| item.publisher.is_some()));
}

fn timestamp(second: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(second).unwrap()
}
