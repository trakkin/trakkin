use std::{
    collections::BTreeMap,
    fs::File,
    io,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use sigstore_verify::crypto::KeyPair;
use sqlx::types::Json;
use trakkin_provider_sdk::{
    control::{self, ControlProvider},
    library::LibraryProvider,
    read_launch_request, serve_provider,
};

use crate::{
    adapters::provider_oci::{
        Attestations, ProviderArtifactFuture, ProviderInspectionFuture, ProviderReleasesFuture,
    },
    services::providers::{
        publisher::tests::{public_key, signed_bundle},
        *,
    },
    testing::{TestDatabase, providers},
};

const REPOSITORY: &str = "registry.example/providers";
const VERSION: &str = "TRAKKIN_TEST_PROVIDER_VERSION";
pub(super) const KEY: &str = "dev.trakkin.fixture";
pub(super) const VERSIONS: [&str; 4] = ["1.0.0", "1.1.0", "1.2.0", "1.3.0"];

struct Fixture<const VERSION: usize>;

/// A registry whose releases the tests publish and delete.
pub(super) struct Releases {
    signer: KeyPair,
    pub(super) offline: AtomicBool,
    tags: Mutex<BTreeMap<Version, String>>,
    pub(super) artifacts: Mutex<BTreeMap<String, PulledProviderArtifact>>,
}

/// A provider registry with one trusted source, which signs the releases of one provider.
pub(super) struct Harness {
    pub(super) database: TestDatabase,
    pub(super) registry: PostgresProviderRegistry,
    pub(super) management: ProbedProviderRegistry,
    pub(super) releases: Arc<Releases>,
    pub(super) source_id: Uuid,
    pub(super) provider_id: String,
}

pub(crate) fn registry(database: &TestDatabase) -> PostgresProviderRegistry {
    let root = database.path();
    PostgresProviderRegistry::new(
        database.pool.clone(),
        root.join("providers"),
        root.join("runtime"),
    )
}

#[trakkin_provider_sdk::async_trait]
impl<const INDEX: usize> ControlProvider for Fixture<INDEX> {
    const PROVIDER_ID: &'static str = KEY;
    const PROVIDER_VERSION: &'static str = VERSIONS[INDEX];

    async fn validate_connection(
        &self,
        _: control::ConnectionConfiguration,
    ) -> control::Result<Vec<control::FieldProblem>> {
        Ok(Vec::new())
    }

    async fn open_connection(
        &self,
        _: control::ConnectionConfiguration,
    ) -> control::Result<control::OpenConnectionResult> {
        Err(trakkin_provider_sdk::library::Failure::unsupported())
    }

    async fn discover_libraries(&self) -> control::Result<control::DiscoverLibrariesResult> {
        Err(trakkin_provider_sdk::library::Failure::unsupported())
    }
}

impl<const INDEX: usize> LibraryProvider for Fixture<INDEX> {}

impl Releases {
    pub(super) fn publish(&self, version: &str, protocol: &str, content: &str) -> String {
        let mut metadata = providers::metadata(KEY);
        metadata["version"] = version.into();
        metadata["protocol"] = protocol.into();
        // The release is a script that runs this test program as the provider.
        let program = std::env::current_exe().unwrap();
        let module = module_path!().split_once("::").unwrap().1;
        let binary = format!(
            r#"#!/bin/bash
# {content}
export {VERSION}={version}
exec 3>&1 >&2
exec '{}' --exact {module}::provider_program
"#,
            program.display()
        );
        let binary = binary.into_bytes();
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
        let mut tags = self.tags.lock().unwrap();
        tags.insert(version.parse().unwrap(), index_digest.clone());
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
                provider_id: format!("{}/{KEY}", source.id),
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
    pub(super) async fn start() -> Self {
        let database = TestDatabase::create().await;
        let mut registry = registry(&database);
        let releases = Arc::new(Releases {
            signer: KeyPair::generate_ecdsa_p256().unwrap(),
            offline: AtomicBool::default(),
            tags: Mutex::default(),
            artifacts: Mutex::default(),
        });
        registry.artifact_source = releases.clone();
        let source_id = Uuid::new_v4();
        sqlx::query(
            r#"
INSERT INTO provider_sources (id, repository_url, publisher, trusted_at)
VALUES ($1, $2, $3, current_timestamp)
"#,
        )
        .bind(source_id)
        .bind(format!("https://{REPOSITORY}"))
        .bind(Json(public_key(&releases.signer)))
        .execute(&database.pool)
        .await
        .unwrap();
        Self {
            database,
            management: ProbedProviderRegistry::new(registry.clone()),
            registry,
            releases,
            source_id,
            provider_id: format!("{source_id}/{KEY}"),
        }
    }

    pub(super) fn publish(&self, version: &str) -> String {
        self.rebuild(version, "")
    }

    pub(super) fn rebuild(&self, version: &str, content: &str) -> String {
        self.releases.publish(
            version,
            &trakkin_provider_sdk::PROTOCOL_VERSION.to_string(),
            content,
        )
    }

    pub(super) async fn install(&self, version: &str, digest: &str) -> ProviderSnapshot {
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

    pub(super) async fn change(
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

    pub(super) async fn set_policy(&self, policy: ProviderUpdatePolicy) {
        sqlx::query("UPDATE providers SET update_policy = $1")
            .bind(policy)
            .execute(&self.database.pool)
            .await
            .unwrap();
    }

    pub(super) async fn refresh(&self) -> ProviderSnapshot {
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

    pub(super) async fn versions(&self) -> Vec<String> {
        let history = self.management.history(&self.provider_id).await.unwrap();
        history.into_iter().map(|item| item.version).collect()
    }

    pub(super) fn copies(&self) -> usize {
        let artifacts = self.registry.persistent_root.join("artifacts");
        artifacts.read_dir().unwrap().count()
    }
}

/// Not a test: the scripts of `Releases::publish` start it to serve the provider.
#[tokio::test]
async fn provider_program() {
    let Ok(version) = std::env::var(VERSION) else {
        return;
    };
    let launch = read_launch_request(io::stdin().lock()).unwrap();
    let ready = File::options().write(true).open("/dev/fd/3").unwrap();
    match VERSIONS.iter().position(|known| *known == version) {
        Some(0) => serve_provider(&launch, Fixture::<0>, ready).await,
        Some(1) => serve_provider(&launch, Fixture::<1>, ready).await,
        Some(2) => serve_provider(&launch, Fixture::<2>, ready).await,
        Some(3) => serve_provider(&launch, Fixture::<3>, ready).await,
        _ => panic!("unknown fixture version"),
    }
    .unwrap();
}
