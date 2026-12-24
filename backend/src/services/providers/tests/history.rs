use std::{
    collections::BTreeMap,
    fs::File,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use sigstore_verify::crypto::KeyPair;
use sqlx::types::Json;
use trakkin_provider_sdk::{
    control::{self, ControlResult, ProviderControl, model},
    library::LibraryProvider,
    read_launch_request, serve_provider,
};

use super::fixtures;
use crate::{
    adapters::provider_oci::{
        Attestations, ProviderArtifactFuture, ProviderInspectionFuture, ProviderReleasesFuture,
    },
    runtime::dump,
    services::providers::{
        publisher::tests::{public_key, signed_bundle},
        *,
    },
    storage::{connections::ConnectionMasterKey, database::DatabaseRuntime},
};

const REPOSITORY: &str = "registry.example/providers";
const VERSION: &str = "TRAKKIN_TEST_PROVIDER_VERSION";
const VERSIONS: [&str; 4] = ["1.0.0", "1.1.0", "1.2.0", "1.3.0"];

struct Fixture<const VERSION: usize>;

struct Releases {
    signer: KeyPair,
    offline: AtomicBool,
    tags: Mutex<BTreeMap<Version, String>>,
    artifacts: Mutex<BTreeMap<String, PulledProviderArtifact>>,
}

struct Harness {
    database: DatabaseRuntime,
    registry: PostgresProviderRegistry,
    management: ProbedProviderRegistry,
    releases: Arc<Releases>,
    source_id: Uuid,
    provider_id: String,
    _directory: tempfile::TempDir,
}

#[control::async_trait]
impl<const INDEX: usize> ProviderControl for Fixture<INDEX> {
    const PROVIDER_ID: &'static str = "dev.trakkin.fixture";
    const PROVIDER_VERSION: &'static str = VERSIONS[INDEX];

    async fn validate_connection(
        &self,
        _: model::ConnectionConfiguration,
    ) -> ControlResult<Vec<model::FieldProblem>> {
        Ok(Vec::new())
    }

    async fn open_connection(
        &self,
        _: model::ConnectionConfiguration,
    ) -> ControlResult<model::OpenConnectionResult> {
        Err(trakkin_provider_sdk::library::Failure::unsupported())
    }

    async fn discover_sources(&self) -> ControlResult<model::DiscoverSourcesResult> {
        Err(trakkin_provider_sdk::library::Failure::unsupported())
    }
}

impl<const INDEX: usize> LibraryProvider for Fixture<INDEX> {}

impl Releases {
    fn publish(&self, version: &str, protocol: &str, content: &str) -> String {
        let platform = host_platform();
        let mut metadata = fixtures::metadata(&platform);
        metadata["version"] = version.into();
        metadata["protocol"] = protocol.into();
        let binary = format!(
            "#!/bin/bash\n# {content}\nexport {VERSION}={version}\nexec 3>&1 >&2\nexec '{}' --exact {}::provider_process\n",
            std::env::current_exe().unwrap().display(),
            module_path!().split_once("::").unwrap().1,
        )
        .into_bytes();
        let sha256 = |bytes: &[u8]| format!("sha256:{}", hex::encode(Sha256::digest(bytes)));
        let binary_digest = sha256(&binary);
        let index_digest = sha256(binary_digest.as_bytes());
        self.artifacts.lock().unwrap().insert(
            index_digest.clone(),
            PulledProviderArtifact {
                metadata: serde_json::from_value(metadata.clone()).unwrap(),
                metadata_value: metadata,
                binary,
                index_digest: index_digest.clone(),
                binary_digest,
            },
        );
        self.tags
            .lock()
            .unwrap()
            .insert(version.parse().unwrap(), index_digest.clone());
        index_digest
    }

    fn online(&self) -> Result<(), ApplicationError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderUnavailable,
                "fixture registry is offline",
            ));
        }
        Ok(())
    }
}

impl ProviderArtifactSource for Releases {
    fn attestations<'a>(&'a self, _: &'a str, digest: &'a str) -> Attestations<'a> {
        Box::pin(async move {
            self.online()?;
            Ok(vec![signed_bundle(&self.signer, REPOSITORY, digest)])
        })
    }

    fn list_releases<'a>(
        &'a self,
        source: &'a ProviderSourceSnapshot,
    ) -> ProviderReleasesFuture<'a> {
        Box::pin(async move {
            self.online()?;
            let tags = self.tags.lock().unwrap();
            Ok(vec![AvailableProviderSnapshot {
                provider_id: format!("{}/dev.trakkin.fixture", source.id),
                versions: tags.keys().rev().map(Version::to_string).collect(),
            }])
        })
    }

    fn inspect<'a>(
        &'a self,
        _: &'a ProviderSourceSnapshot,
        _: &'a str,
        version: &'a Version,
        _: &'a str,
    ) -> ProviderInspectionFuture<'a> {
        Box::pin(async move {
            self.online()?;
            let digest = self.tags.lock().unwrap()[version].clone();
            let artifact = self.artifacts.lock().unwrap()[&digest].clone();
            Ok(InspectedProviderArtifact {
                metadata: artifact.metadata,
                metadata_value: artifact.metadata_value,
                index_annotations: BTreeMap::new(),
                index_digest: digest.clone(),
                manifest_digest: digest.clone(),
                metadata_digest: digest,
                binary_digest: artifact.binary_digest,
                binary_size: artifact.binary.len(),
                compatibility: ProviderReleaseCompatibility::Compatible,
            })
        })
    }

    fn pull_pinned<'a>(
        &'a self,
        _: &'a ProviderSourceSnapshot,
        _: &'a str,
        _: &'a Version,
        digest: &'a str,
        _: &'a str,
    ) -> ProviderArtifactFuture<'a> {
        Box::pin(async move {
            self.online()?;
            let artifacts = self.artifacts.lock().unwrap();
            artifacts.get(digest).cloned().ok_or_else(|| {
                ApplicationError::new(
                    ApplicationErrorCode::ProviderNotFound,
                    "fixture release was deleted",
                )
            })
        })
    }
}

impl Harness {
    async fn start() -> Self {
        let directory = crate::testing::prepared_directory().await;
        let (database, mut registry) = fixtures::registry(directory.path()).await;
        let source_id = Uuid::new_v4();
        let releases = Arc::new(Releases {
            signer: KeyPair::generate_ecdsa_p256().unwrap(),
            offline: AtomicBool::default(),
            tags: Mutex::default(),
            artifacts: Mutex::default(),
        });
        sqlx::query(
            "INSERT INTO provider_sources (id, repository_url, publisher, trusted_at)
VALUES ($1, $2, $3, CURRENT_TIMESTAMP)
",
        )
        .bind(source_id)
        .bind(format!("https://{REPOSITORY}"))
        .bind(Json(public_key(&releases.signer)))
        .execute(&database.pool())
        .await
        .unwrap();
        registry.artifact_source = releases.clone();
        Self {
            database,
            management: ProbedProviderRegistry::new(registry.clone()),
            registry,
            releases,
            source_id,
            provider_id: format!("{source_id}/dev.trakkin.fixture"),
            _directory: directory,
        }
    }

    fn publish(&self, version: &str) -> String {
        self.rebuild(version, "")
    }

    fn rebuild(&self, version: &str, content: &str) -> String {
        self.releases.publish(
            version,
            &trakkin_provider_sdk::PROTOCOL_VERSION.to_string(),
            content,
        )
    }

    async fn install(&self, version: &str, digest: &str) -> ProviderSnapshot {
        self.management
            .install(InstallProvider {
                source_id: self.source_id,
                provider_id: self.provider_id.clone(),
                version: version.into(),
                index_digest: digest.into(),
                artifact_id: Uuid::new_v4(),
                update_policy: ProviderUpdatePolicy::Manual,
                installed_at: OffsetDateTime::now_utc(),
            })
            .await
            .unwrap()
    }

    async fn change(
        &self,
        version: &str,
        digest: &str,
    ) -> Result<ProviderSnapshot, ApplicationError> {
        self.management
            .change_release(
                ChangeProviderRelease {
                    provider_id: self.provider_id.clone(),
                    artifact_id: Uuid::new_v4(),
                    version: version.into(),
                    index_digest: digest.into(),
                    changed_at: OffsetDateTime::now_utc(),
                },
                false,
            )
            .await
    }

    async fn set_policy(&self, policy: ProviderUpdatePolicy) {
        sqlx::query("UPDATE providers SET update_policy = $1")
            .bind(policy)
            .execute(&self.database.pool())
            .await
            .unwrap();
    }

    async fn refresh(&self) -> ProviderSnapshot {
        self.management
            .refresh(
                RefreshProviderSource {
                    source_id: self.source_id,
                    checked_at: OffsetDateTime::now_utc(),
                },
                true,
            )
            .await
            .unwrap();
        self.registry.provider(&self.provider_id).await.unwrap()
    }

    async fn versions(&self) -> Vec<String> {
        let history = self.management.history(&self.provider_id).await.unwrap();
        history.into_iter().map(|item| item.version).collect()
    }

    fn copies(&self) -> usize {
        std::fs::read_dir(self.registry.persistent_root.join("artifacts"))
            .unwrap()
            .count()
    }
}

/// Serves the provider that `Releases::publish` wraps in a script. Does nothing in a normal test run.
#[tokio::test]
async fn provider_process() {
    let Ok(version) = std::env::var(VERSION) else {
        return;
    };
    let launch = read_launch_request(std::io::stdin().lock()).unwrap();
    let ready = std::fs::File::options()
        .write(true)
        .open("/dev/fd/3")
        .unwrap();
    match VERSIONS.iter().position(|known| *known == version) {
        Some(0) => serve_provider(&launch, Fixture::<0>, ready).await,
        Some(1) => serve_provider(&launch, Fixture::<1>, ready).await,
        Some(2) => serve_provider(&launch, Fixture::<2>, ready).await,
        Some(3) => serve_provider(&launch, Fixture::<3>, ready).await,
        _ => panic!("unknown fixture version"),
    }
    .unwrap();
}

#[tokio::test]
async fn any_release_can_become_active_while_two_copies_stay_on_disk() {
    let h = Harness::start().await;
    let [oldest, first, second, third] = VERSIONS.map(|version| h.publish(version));
    let installed = h.install("1.1.0", &first).await;
    assert_eq!(installed.previous_release, None);
    h.set_policy(ProviderUpdatePolicy::Automatic).await;
    h.change("1.2.0", &second).await.unwrap();
    let updated = h.change("1.3.0", &third).await.unwrap();
    assert_eq!(updated.version, "1.3.0");
    assert_eq!(updated.update_policy, ProviderUpdatePolicy::Automatic);
    assert!(updated.installed_at > installed.installed_at);
    assert_eq!(
        updated.previous_release,
        Some(PreviousProviderRelease {
            version: "1.2.0".into(),
            index_digest: second.clone(),
            compatible: true,
        })
    );
    assert_eq!(h.copies(), 2);
    assert_eq!(h.versions().await, ["1.3.0", "1.2.0", "1.1.0"]);
    let repeated = h.change("1.3.0", &third).await.unwrap_err();
    assert_eq!(repeated.code, ApplicationErrorCode::ProviderConflict);

    h.releases.offline.store(true, Ordering::SeqCst);
    let unavailable = h.change("1.1.0", &first).await.unwrap_err();
    assert_eq!(unavailable.code, ApplicationErrorCode::ProviderUnavailable);
    let returned = h.change("1.2.0", &second).await.unwrap();
    assert_eq!(returned.update_policy, ProviderUpdatePolicy::Manual);
    assert_eq!(returned.previous_release.unwrap().version, "1.3.0");
    let target = h.registry.resolve(&h.provider_id).await.unwrap();
    assert_eq!(target.version, "1.2.0");

    h.releases.offline.store(false, Ordering::SeqCst);
    let never_installed = h.change("1.0.0", &oldest).await.unwrap();
    assert_eq!(never_installed.version, "1.0.0");
    assert_eq!(h.copies(), 2);
    assert_eq!(
        h.versions().await,
        ["1.0.0", "1.2.0", "1.3.0", "1.2.0", "1.1.0"]
    );

    h.management
        .remove_provider(RemoveProvider {
            provider_id: h.provider_id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(h.copies(), 0);
    let removed = h.management.history(&h.provider_id).await.unwrap_err();
    assert_eq!(removed.code, ApplicationErrorCode::ProviderNotFound);
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn rejected_releases_leave_the_installed_one_active() {
    let h = Harness::start().await;
    let incompatible = h.releases.publish("1.0.0", "99.0.0", "");
    let installed = h.publish("1.1.0");
    let newer = h.publish("1.2.0");
    h.install("1.1.0", &installed).await;
    assert!(h.change("1.0.0", &incompatible).await.is_err());
    let mislabelled = h.change("1.0.0", &newer).await;
    assert!(mislabelled.is_err());
    h.set_policy(ProviderUpdatePolicy::Pinned).await;
    let pinned = h.change("1.2.0", &newer).await.unwrap_err();
    assert!(pinned.message.contains("Unpin"));
    assert_eq!(h.copies(), 1);
    assert_eq!(h.versions().await, ["1.1.0"]);
    let current = h.registry.provider(&h.provider_id).await.unwrap();
    assert_eq!(current.index_digest, installed);
    assert_eq!(current.last_update_error, None);
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn automatic_updates_install_a_replaced_version_until_the_saved_copy_returns() {
    let h = Harness::start().await;
    let original = h.publish("1.1.0");
    h.install("1.1.0", &original).await;
    h.set_policy(ProviderUpdatePolicy::Automatic).await;
    assert_eq!(h.refresh().await.index_digest, original);

    let replacement = h.rebuild("1.1.0", "rebuilt");
    let updated = h.refresh().await;
    assert_eq!(updated.index_digest, replacement);
    assert_eq!(updated.update_policy, ProviderUpdatePolicy::Automatic);
    assert_eq!(updated.last_update_error, None);
    assert_eq!(updated.available_update, None);
    assert_eq!(updated.previous_release.unwrap().index_digest, original);

    let returned = h.change("1.1.0", &original).await.unwrap();
    assert_eq!(returned.update_policy, ProviderUpdatePolicy::Manual);
    let refreshed = h.refresh().await;
    assert_eq!(refreshed.index_digest, original);
    assert_eq!(
        refreshed.available_update.unwrap().index_digest,
        replacement
    );

    h.set_policy(ProviderUpdatePolicy::Automatic).await;
    let accepted = h.change("1.1.0", &replacement).await.unwrap();
    assert_eq!(accepted.update_policy, ProviderUpdatePolicy::Automatic);
    assert_eq!(h.versions().await, ["1.1.0"; 4]);
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn refreshing_a_source_replaces_unusable_copies_of_the_installed_release() {
    let h = Harness::start().await;
    let digest = h.publish("1.0.0");
    h.install("1.0.0", &digest).await;
    h.set_policy(ProviderUpdatePolicy::Pinned).await;
    let target = h.registry.resolve(&h.provider_id).await.unwrap();
    let moved = h.rebuild("1.0.0", "rebuilt");
    assert_ne!(moved, digest);

    h.registry.remove_artifact(target.artifact_id).await;
    h.registry.reconcile().await.unwrap();
    let missing = h.registry.provider(&h.provider_id).await.unwrap();
    assert!(missing.last_update_error.unwrap().contains("missing"));
    assert!(h.registry.resolve(&h.provider_id).await.is_err());
    let deleted = h
        .releases
        .artifacts
        .lock()
        .unwrap()
        .remove(&digest)
        .unwrap();
    let withdrawn = h.refresh().await;
    assert!(withdrawn.last_update_error.unwrap().contains("deleted"));

    h.releases
        .artifacts
        .lock()
        .unwrap()
        .insert(digest.clone(), deleted);
    let repaired = h.refresh().await;
    assert_eq!(repaired.index_digest, digest);
    assert_eq!(repaired.update_policy, ProviderUpdatePolicy::Pinned);
    assert_eq!(repaired.last_update_error, None);
    assert_eq!(h.versions().await, ["1.0.0"]);
    let resolved = h.registry.resolve(&h.provider_id).await.unwrap();
    assert_eq!(resolved.artifact_id, target.artifact_id);

    let other = if h.registry.platform == "linux/amd64" {
        "linux/arm64"
    } else {
        "linux/amd64"
    };
    sqlx::query("UPDATE provider_installations SET platform = $1")
        .bind(other)
        .execute(&h.database.pool())
        .await
        .unwrap();
    assert!(h.registry.resolve(&h.provider_id).await.is_err());
    assert_eq!(h.refresh().await.platform, h.registry.platform);
    h.registry.resolve(&h.provider_id).await.unwrap();
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn refreshing_a_source_after_a_restore_downloads_the_installed_release() {
    let h = Harness::start().await;
    let digest = h.publish("1.0.0");
    h.install("1.0.0", &digest).await;
    let installed = h.registry.resolve(&h.provider_id).await.unwrap();
    let output = tempfile::tempdir().unwrap();
    let file = output.path().join("trakkin.dump");
    dump::create(h._directory.path(), File::create(&file).unwrap())
        .await
        .unwrap();
    h.database.shutdown().await.unwrap();

    let restored = output.path().join("restored");
    let master_key = ConnectionMasterKey::new([7; 32]);
    dump::restore(&restored, File::open(&file).unwrap(), &master_key)
        .await
        .unwrap();
    let (database, mut registry) = fixtures::registry(&restored).await;
    registry.artifact_source = h.releases;
    registry.reconcile().await.unwrap();
    assert!(registry.resolve(&h.provider_id).await.is_err());
    let refresh = RefreshProviderSource {
        source_id: h.source_id,
        checked_at: OffsetDateTime::now_utc(),
    };
    ProbedProviderRegistry::new(registry.clone())
        .refresh(refresh, true)
        .await
        .unwrap();
    let resolved = registry.resolve(&h.provider_id).await.unwrap();
    assert_eq!(resolved.artifact_id, installed.artifact_id);
    database.shutdown().await.unwrap();
}
