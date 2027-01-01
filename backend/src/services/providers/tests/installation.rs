use std::sync::atomic::{AtomicBool, Ordering};

use super::fixtures::{self, KEY};
use crate::{
    adapters::provider_oci::{ProviderArtifactFuture, ProviderReleasesFuture},
    services::providers::*,
    testing::{TestDatabase, providers},
};

struct RevocableSource {
    artifact: PulledProviderArtifact,
    pool: PgPool,
    revoke: AtomicBool,
}

impl ProviderArtifactSource for RevocableSource {
    fn list_releases<'a>(&'a self, _: &'a ProviderSourceSnapshot) -> ProviderReleasesFuture<'a> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn pull_pinned<'a>(
        &'a self,
        source: &'a ProviderSourceSnapshot,
        _: &'a str,
        _: &'a Version,
        _: &'a str,
        _: &'a str,
    ) -> ProviderArtifactFuture<'a> {
        Box::pin(async move {
            if self.revoke.load(Ordering::SeqCst) {
                sqlx::query(
                    "UPDATE provider_sources SET revoked_at = current_timestamp WHERE id = $1",
                )
                .bind(source.id)
                .execute(&self.pool)
                .await
                .unwrap();
            }
            Ok(self.artifact.clone())
        })
    }
}

#[tokio::test]
async fn only_the_approved_origin_and_bytes_can_start_a_probe() {
    let database = TestDatabase::create().await;
    let pool = &database.pool;
    let mut registry = fixtures::registry(&database);
    let [source_id, other] = [Uuid::new_v4(), Uuid::new_v4()];
    for source in [source_id, other] {
        providers::seed_source(pool, source).await;
    }
    let started = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    started.set_nonblocking(true).unwrap();
    let port = started.local_addr().unwrap().port();
    let binary = format!("#!/bin/bash\n: > /dev/tcp/127.0.0.1/{port}\nexit 1\n").into_bytes();
    let metadata = providers::metadata(KEY);
    let digest = format!("sha256:{}", "a".repeat(64));
    let source = Arc::new(RevocableSource {
        artifact: PulledProviderArtifact {
            metadata: serde_json::from_value(metadata.clone()).unwrap(),
            metadata_value: metadata,
            binary_digest: format!("sha256:{}", hex::encode(Sha256::digest(&binary))),
            binary,
            index_digest: digest.clone(),
        },
        pool: pool.clone(),
        revoke: false.into(),
    });
    registry.artifact_source = source.clone();
    let management = ProbedProviderRegistry::new(registry.clone());
    let command = InstallProvider {
        source_id,
        provider_id: format!("{source_id}/{KEY}"),
        version: providers::VERSION.into(),
        index_digest: digest,
        artifact_id: Uuid::new_v4(),
        installed_at: OffsetDateTime::now_utc(),
        update_policy: ProviderUpdatePolicy::Manual,
    };
    for invalid in [
        InstallProvider {
            index_digest: format!("sha256:{}", "b".repeat(64)),
            ..command.clone()
        },
        InstallProvider {
            source_id: other,
            ..command.clone()
        },
    ] {
        assert!(management.install(invalid).await.is_err());
        assert!(started.accept().is_err());
    }
    source.revoke.store(true, Ordering::SeqCst);
    assert!(management.install(command.clone()).await.is_err());
    assert!(started.accept().is_err());
    assert!(!registry.artifact_directory(command.artifact_id).exists());
    sqlx::query("UPDATE provider_sources SET revoked_at = NULL WHERE id = $1")
        .bind(source_id)
        .execute(pool)
        .await
        .unwrap();
    source.revoke.store(false, Ordering::SeqCst);
    let abandoned = registry
        .persistent_root
        .join("staging")
        .join(Uuid::new_v4().to_string());
    std::fs::create_dir_all(&abandoned).unwrap();
    std::fs::write(abandoned.join(PROVIDER_EXECUTABLE), &source.artifact.binary).unwrap();
    registry.reconcile().await.unwrap();
    assert!(!abandoned.exists());
    assert!(started.accept().is_err());
    assert!(management.install(command.clone()).await.is_err());
    started.accept().unwrap();
    assert!(!registry.artifact_directory(command.artifact_id).exists());
}
