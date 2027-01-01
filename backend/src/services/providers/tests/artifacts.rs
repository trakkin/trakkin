use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    time::Duration,
};

use sqlx::postgres::PgPoolOptions;

use crate::services::providers::*;

#[tokio::test]
async fn only_one_registry_changes_installations_at_a_time() {
    let directory = tempfile::tempdir().unwrap();
    let pool = PgPoolOptions::new().connect_lazy("postgresql://localhost/trakkin");
    let pool = pool.unwrap();
    let [first, second] = ["one", "two"].map(|runtime| {
        let runtime = directory.path().join(runtime);
        PostgresProviderRegistry::new(pool.clone(), directory.path(), runtime)
    });
    let lock = first.acquire_lifecycle_lock().await.unwrap();
    let waiting = second.acquire_lifecycle_lock();
    tokio::pin!(waiting);
    let blocked = tokio::time::timeout(Duration::from_millis(20), &mut waiting).await;
    assert!(blocked.is_err());
    drop(lock);
    waiting.await.unwrap();
}

#[tokio::test]
async fn a_linked_executable_is_not_a_valid_artifact() {
    let directory = tempfile::tempdir().unwrap();
    let digest = format!("sha256:{}", hex::encode(Sha256::digest(b"provider")));
    let executable = directory.path().join(PROVIDER_EXECUTABLE);
    let outside = tempfile::NamedTempFile::new().unwrap();
    fs::write(&outside, b"provider").unwrap();
    symlink(&outside, &executable).unwrap();
    let matches = || artifact_matches(directory.path(), &digest);
    assert!(!matches().await.unwrap());
    fs::remove_file(&executable).unwrap();
    fs::copy(&outside, &executable).unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();
    assert!(matches().await.unwrap());
}
