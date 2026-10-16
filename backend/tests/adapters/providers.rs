#![cfg(all(feature = "embedded-database", unix))]

#[path = "../support/native_oci.rs"]
mod native_publisher;

use std::{collections::BTreeMap, path::PathBuf};

use serde::Deserialize;
use tempfile::tempdir;
use time::OffsetDateTime;
use trakkin::{
    adapters::{
        contract::{
            AdapterConfiguration, AdapterLauncher, AdapterRetirement, AdapterSecret,
            AdapterSession, AdapterSetting, LaunchAdapter,
        },
        provider::AdapterProcessLauncher,
    },
    models::{
        providers::{
            InspectProviderRelease, InstallProvider, ProviderRegistryApi, RefreshProviderSource,
            TrustProviderSource,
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
            trust_execution: true,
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
            session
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
        }
        assert_eq!(session.retire().await.unwrap(), AdapterRetirement::Graceful);
    }
    database.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires a disposable loopback registry and release fixtures for 0.0.0 and 0.0.1"]
async fn installation_and_replacement() {
    let repo = std::env::var("TRAKKIN_APP_TEST_PROVIDER_MUTATION_REPOSITORY_URL").unwrap();
    let repository = repo.strip_prefix("http://127.0.0.1:").unwrap();
    let repository = format!("127.0.0.1:{repository}");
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
            trust_execution: true,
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
        installed_at: timestamp(2),
    };
    let other = publish("example.second", "0.0.0", "0.0.0");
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
    manager.install_provider(command).await.unwrap();
    let refresh = || {
        manager.refresh_provider_source(RefreshProviderSource {
            source_id: SOURCE_ID,
            checked_at: OffsetDateTime::now_utc(),
        })
    };
    let next = publish("example.release", "0.0.1", "0.0.1");
    refresh().await.unwrap();
    let discovered = manager.list_providers().await.unwrap().remove(0);
    assert_eq!(discovered.index_digest, digest);
    assert_eq!(discovered.available_update.unwrap().index_digest, next);
    let updated = manager
        .update_provider(trakkin::models::providers::UpdateProvider {
            provider_id: id,
            artifact_id: Uuid::from_u128(12),
            version: "0.0.1".to_owned(),
            index_digest: next.clone(),
            updated_at: OffsetDateTime::now_utc(),
        })
        .await
        .unwrap();
    assert_eq!(updated.index_digest, next);
}

fn timestamp(second: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(second).unwrap()
}
