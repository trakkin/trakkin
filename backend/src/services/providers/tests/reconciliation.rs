use std::{fs, os::unix::fs::PermissionsExt};

use super::fixtures;
use crate::{
    services::providers::*,
    testing::{TestDatabase, providers},
};

#[tokio::test]
async fn reconciliation_keeps_selected_releases_and_blocks_missing_or_damaged_ones() {
    let database = TestDatabase::create().await;
    let pool = &database.pool;
    let registry = fixtures::registry(&database);
    let write = |artifact, binary: &str| {
        let directory = registry.artifact_directory(artifact);
        fs::create_dir_all(&directory).unwrap();
        let file = directory.join(PROVIDER_EXECUTABLE);
        fs::write(&file, binary).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o500)).unwrap();
    };
    let mut installed = Vec::new();
    for (key, stored) in [
        ("valid", Some("valid")),
        ("missing", None),
        ("damaged", Some("other bytes")),
    ] {
        let source = Uuid::new_v4();
        let artifact = providers::seed(pool, source, key, key.as_bytes()).await;
        if let Some(stored) = stored {
            write(artifact, stored);
        }
        installed.push((format!("{source}/{key}"), artifact));
    }
    let [(valid, selected), (missing, lost), (damaged, _)] = installed.as_slice() else {
        unreachable!()
    };
    let mut earlier = Vec::new();
    for binary in ["older", "previous"] {
        let version = providers::VERSION;
        let artifact = providers::seed_release(pool, *selected, version, binary.as_bytes()).await;
        write(artifact, binary);
        earlier.push(artifact);
    }
    sqlx::query("UPDATE providers SET previous_artifact_id = $1 WHERE artifact_id = $2")
        .bind(earlier[1])
        .bind(selected)
        .execute(pool)
        .await
        .unwrap();
    write(Uuid::new_v4(), "orphan");
    let staging = registry.persistent_root.join("staging");
    fs::create_dir_all(staging.join("interrupted")).unwrap();
    fs::create_dir_all(registry.runtime_root.join("stale")).unwrap();
    let unmanaged = registry.runtime_root.with_file_name("keep");
    fs::write(&unmanaged, "unmanaged data").unwrap();

    registry.reconcile().await.unwrap();
    let kept = registry.persistent_root.join("artifacts").read_dir();
    let mut kept = kept
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    kept.sort();
    let mut expected = [*selected, earlier[1]].map(|artifact| artifact.to_string());
    expected.sort();
    assert_eq!(kept, expected);
    for emptied in [&staging, &registry.runtime_root] {
        assert_eq!(emptied.read_dir().unwrap().count(), 0);
    }
    assert!(unmanaged.is_file());
    let resolved = registry.resolve(valid).await.unwrap();
    assert_eq!(resolved.artifact_id, *selected);
    assert!(resolved.executable.is_file());
    let failure = async |provider: &str| {
        let provider = registry.provider(provider).await.unwrap();
        provider.last_update_error
    };
    for provider in [missing, damaged] {
        assert!(registry.resolve(provider).await.is_err());
        let error = failure(provider).await.unwrap();
        assert!(error.contains("missing or damaged"));
    }

    write(*lost, "missing");
    registry.reconcile().await.unwrap();
    let restored = registry.resolve(missing).await.unwrap();
    assert_eq!(restored.artifact_id, *lost);
    assert_eq!(failure(missing).await, None);
}
