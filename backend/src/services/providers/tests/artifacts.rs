#[cfg(unix)]
use std::os::unix::fs::symlink;

use sqlx::postgres::PgPoolOptions;

use crate::services::providers::*;

#[tokio::test]
async fn lifecycle_lock_serializes_registry_instances() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let pool = PgPoolOptions::new()
        .connect_lazy("postgresql://localhost/trakkin")
        .expect("lazy database pool");
    let first_registry = PostgresProviderRegistry::new(
        pool.clone(),
        directory.path(),
        directory.path().join("runtime-one"),
    );
    let second_registry =
        PostgresProviderRegistry::new(pool, directory.path(), directory.path().join("runtime-two"));
    let first_lock = first_registry
        .acquire_lifecycle_lock()
        .await
        .expect("first lifecycle lock");
    let second_lock = tokio::spawn(async move {
        second_registry
            .acquire_lifecycle_lock()
            .await
            .expect("second lifecycle lock")
    });
    tokio::task::yield_now().await;
    assert!(!second_lock.is_finished());

    drop(first_lock);
    tokio::time::timeout(std::time::Duration::from_secs(1), second_lock)
        .await
        .expect("second lock is released")
        .expect("second lock task succeeds");
}

#[cfg(unix)]
#[tokio::test]
async fn artifact_verification_rejects_symlinks() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let artifact = directory.path().join("artifact");
    let outside = directory.path().join("outside");
    tokio::fs::create_dir(&artifact)
        .await
        .expect("artifact directory");
    tokio::fs::write(&outside, b"provider")
        .await
        .expect("outside provider");
    symlink(&outside, artifact.join(PROVIDER_EXECUTABLE)).expect("symlinked provider");
    let digest = format!("sha256:{}", hex::encode(Sha256::digest(b"provider")));

    assert!(
        !artifact_matches(&artifact, &digest)
            .await
            .expect("artifact inspection")
    );
}
