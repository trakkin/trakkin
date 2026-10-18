#[cfg(unix)]
use std::os::unix::fs::symlink;

use sqlx::postgres::PgPoolOptions;

use crate::services::providers::*;

#[tokio::test]
async fn cache_admission_bounds_bytes_and_artifact_count_without_evicting_retained_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let pool = PgPoolOptions::new()
        .connect_lazy("postgresql://localhost/trakkin")
        .unwrap();
    for (index, (maximum_bytes, maximum_artifacts, interrupted_staging)) in
        [(15, 10, false), (100, 1, false), (19, 10, true)]
            .into_iter()
            .enumerate()
    {
        let root = directory.path().join(index.to_string());
        let registry = PostgresProviderRegistry::new(pool.clone(), &root, root.join("runtime"))
            .with_cache_limits(maximum_bytes, maximum_artifacts)
            .unwrap();
        tokio::fs::create_dir_all(root.join("staging"))
            .await
            .unwrap();
        let first = Uuid::from_u128(1);
        registry.stage_artifact(first, b"12345678").await.unwrap();
        if interrupted_staging {
            let pending = root.join("staging").join(Uuid::from_u128(99).to_string());
            tokio::fs::create_dir(&pending).await.unwrap();
            tokio::fs::write(pending.join(PROVIDER_EXECUTABLE), b"12345678")
                .await
                .unwrap();
        }
        let rejected = registry
            .stage_artifact(Uuid::from_u128(2), b"12345678")
            .await
            .unwrap_err();
        assert_eq!(rejected.code, ApplicationErrorCode::ProviderConflict);
        assert_eq!(
            tokio::fs::read(registry.artifact_directory(first).join(PROVIDER_EXECUTABLE))
                .await
                .unwrap(),
            b"12345678"
        );
        assert!(!registry.artifact_directory(Uuid::from_u128(2)).exists());
        assert!(
            !root
                .join("staging")
                .join(Uuid::from_u128(2).to_string())
                .exists()
        );
    }
}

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
