use std::sync::atomic::{AtomicBool, Ordering};

use super::fixtures;
#[cfg(unix)]
use crate::adapters::provider_oci::ProviderArtifactFuture;
use crate::{adapters::provider_oci::ProviderReleasesFuture, services::providers::*};

#[cfg(unix)]
struct RevocableSource {
    artifact: PulledProviderArtifact,
    pool: PgPool,
    revoke: AtomicBool,
}

#[cfg(unix)]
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
                    "UPDATE provider_sources SET revoked_at = CURRENT_TIMESTAMP WHERE id = $1",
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

#[cfg(unix)]
#[tokio::test]
async fn only_the_approved_origin_and_bytes_can_start_a_probe() {
    let directory = tempfile::tempdir().unwrap();
    let (database, mut registry) = fixtures::registry(directory.path()).await;
    let pool = database.pool();
    let source_id = Uuid::new_v4();
    let other = Uuid::new_v4();
    for id in [source_id, other] {
        sqlx::query(
            r#"
INSERT INTO provider_sources (id, repository_url, trusted_at)
VALUES ($1, $2, CURRENT_TIMESTAMP)
"#,
        )
        .bind(id)
        .bind(format!("https://registry.example/{id}"))
        .execute(&pool)
        .await
        .unwrap();
    }
    let started = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    started.set_nonblocking(true).unwrap();
    let port = started.local_addr().unwrap().port();
    let binary = format!("#!/bin/bash\n: > /dev/tcp/127.0.0.1/{port}\nexit 1\n").into_bytes();
    let metadata = fixtures::metadata(&registry.platform);
    let digest = format!("sha256:{}", "a".repeat(64));
    let source = Arc::new(RevocableSource {
        artifact: PulledProviderArtifact {
            metadata: serde_json::from_value(metadata.clone()).unwrap(),
            metadata_value: metadata,
            binary_digest: format!("sha256:{}", hex::encode(Sha256::digest(&binary))),
            binary,
            index_digest: digest.clone(),
            manifest_digest: digest.clone(),
            metadata_digest: digest.clone(),
        },
        pool: pool.clone(),
        revoke: false.into(),
    });
    registry.artifact_source = source.clone();
    let management = ProbedProviderRegistry::new(registry.clone());
    let command = InstallProvider {
        source_id,
        provider_id: format!("{source_id}/dev.trakkin.fixture"),
        version: "0.0.0".into(),
        index_digest: digest,
        artifact_id: Uuid::new_v4(),
        installed_at: OffsetDateTime::now_utc(),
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
        .execute(&pool)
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
    started.accept().expect("approved probe started");
    assert!(!registry.artifact_directory(command.artifact_id).exists());
    database.shutdown().await.unwrap();
}
