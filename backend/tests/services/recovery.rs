#[path = "../support/launch.rs"]
mod launch;

use time::OffsetDateTime;
use trakkin::{
    models::{mappings::SaveMapping, providers::ProviderLaunchResolver},
    runtime::{backup, host::Host},
    services::providers::PostgresProviderRegistry,
    storage::{mappings::MappingUpdates, sync::LockMode},
};

use super::{
    mappings::{add_git_source, mapping_query, mapping_source},
    *,
};

#[tokio::test]
async fn managed_restore_fences_old_plans_and_preserves_dispatched_attempts() {
    let harness = Harness::start().await;
    sqlx::query("DELETE FROM mapping_sources WHERE kind = 'git'")
        .execute(&harness.database.pool())
        .await
        .unwrap();
    let output = tempfile::tempdir().unwrap();
    let root = harness._directory.path();
    std::fs::write(root.join("master.key"), [7; 32]).unwrap();
    let retained = launch::seed_provider(
        &harness.database.pool(),
        output.path(),
        "dev.example.test",
        "retained",
    )
    .await;
    let data = root
        .join("providers/artifacts")
        .join(retained.artifact_id.to_string());
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("provider"), b"fixture").unwrap();
    let service = &harness.service;
    let mappings = &service.preview.mappings;
    let remote = tempfile::tempdir().unwrap();
    let git = GitServer::open(remote.path()).await;
    let original = git
        .commit("example.private://id/a <=> another.private://id/b")
        .await;
    let source = add_git_source(mappings, &git.remote).await;
    MappingUpdates::new(mappings.clone())
        .poll_due(OffsetDateTime::now_utc() + time::Duration::SECOND)
        .await
        .unwrap();
    mappings
        .save(SaveMapping {
            expected_fingerprint: mappings.state().await.unwrap().fingerprint,
            record: "third.private://id/a <=> fourth.private://id/b".into(),
            replaces: None,
        })
        .await
        .unwrap();
    let saved_mappings = mappings.query(mapping_query()).await.unwrap();
    harness.scan().await;
    let saved = harness.save(policy(true)).await;
    service
        .put_lock(
            OWNER_ID,
            DESTINATION,
            "40",
            LockMode::UntilSourcesChange,
            progress(),
        )
        .await
        .unwrap();
    let run = harness.plan(&saved, false).await;
    let lease = service.store.claim_delivery().await.unwrap().unwrap();
    let dispatched = service
        .store
        .claim_writes(&lease, 1)
        .await
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!(
        service
            .store
            .mark_dispatched(&lease, &[dispatched.id], &[])
            .await
            .unwrap()
            .attempts
            .len(),
        1
    );
    let store = &service.catalog.store;
    let scan = store.queue(OWNER_ID, SOURCE).await.unwrap();
    store.claim().await.unwrap().unwrap();
    store
        .put_page(
            &store.target(SOURCE).await.unwrap(),
            scan.id,
            &[item("10", 5)],
            &[],
            Some(ScanStatus::Partial),
        )
        .await
        .unwrap();
    harness.database.shutdown().await.unwrap();
    let archive = output.path().join("private.tar");
    backup::create(root, &archive).unwrap();
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .insert(dispatched.document.item_key.clone(), 5);
    let next = git
        .commit("example.private://id/a <=> another.private://id/c")
        .await;
    assert_ne!(original, next);
    let restored = output.path().join("restore");
    backup::restore(&archive, &restored).unwrap();
    let db = DatabaseRuntime::start(&restored).await.unwrap();
    let pool = db.pool();
    let host = Host::from_database(db, OffsetDateTime::now_utc())
        .await
        .unwrap();
    host.prepare_restore(&restored).await.unwrap();
    let registry = PostgresProviderRegistry::new(
        pool.clone(),
        restored.join("providers"),
        output.path().join("runtime"),
    );
    let Err(reason) = registry.resolve_provider(&retained.provider_id).await else {
        panic!("untrusted executable materialized")
    };
    assert!(reason.to_string().contains("trust"), "{reason}");
    let status = trakkin::services::operations::OperationsService::new(pool.clone())
        .libraries(OWNER_ID)
        .await
        .unwrap();
    let destination = status
        .iter()
        .find(|row| row.source_id == DESTINATION)
        .unwrap();
    assert!(
        destination.restore_pending
            && destination.last_complete_at.is_some()
            && destination.oldest_uncertain_at.is_some()
    );
    assert!(destination.oldest_queued_at.is_none());
    let store = SyncStore::new(pool.clone());
    let result = store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(result.run.status, RunStatus::Failed);
    assert_eq!(result.writes.len(), 3);
    for write in result.writes {
        if write.id == dispatched.id {
            assert_eq!((write.status, write.attempts), (WriteStatus::Uncertain, 1));
        } else {
            assert_eq!((write.status, write.attempts), (WriteStatus::Blocked, 0));
        }
    }
    assert!(
        !store
            .policy(OWNER_ID, saved.id)
            .await
            .unwrap()
            .draft
            .enabled
    );
    assert!(store.claim_delivery().await.unwrap().is_none());
    assert_eq!(store.locks(DESTINATION, "40").await.unwrap().len(), 1);
    let catalog = CatalogStore::new(pool.clone());
    assert!(catalog.target(SOURCE).await.is_err());
    assert_eq!(
        catalog
            .latest(OWNER_ID, SOURCE)
            .await
            .unwrap()
            .unwrap()
            .status,
        ScanStatus::Partial
    );
    let mappings = Arc::new(
        MappingStore::open(pool.clone(), &restored.join("mapping-repositories"))
            .await
            .unwrap(),
    );
    assert_eq!(
        mappings.query(mapping_query()).await.unwrap(),
        saved_mappings
    );
    assert_eq!(
        mapping_source(&mappings, &source).await.revision,
        Some(original)
    );
    MappingUpdates::new(mappings.clone())
        .poll_due(OffsetDateTime::now_utc() + time::Duration::minutes(2))
        .await
        .unwrap();
    assert_eq!(
        mapping_source(&mappings, &source).await.revision,
        Some(next)
    );
    sqlx::query("UPDATE connections SET status = 'ready' WHERE provider_id = $1")
        .bind(support::PROVIDER)
        .execute(&pool)
        .await
        .unwrap();
    let catalog = CatalogService {
        store: catalog,
        gateway: harness.gateway.clone(),
    };
    let service = SyncService::new(catalog, mappings, store);
    let enable = || service.save_policy(OWNER_ID, None, policy(true));
    assert!(enable().await.is_err());
    service
        .store
        .resolve_attempt(OWNER_ID, run, dispatched.id, 1, AttemptAction::CheckAgain)
        .await
        .unwrap();
    assert!(service.execute_next().await.unwrap());
    let recovered = service.store.run(OWNER_ID, run).await.unwrap();
    assert!(
        recovered
            .writes
            .iter()
            .any(|w| w.id == dispatched.id && w.status == WriteStatus::Applied)
    );
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
    sync::scan(&service.catalog, [SOURCE, DESTINATION]).await;
    enable().await.unwrap();
    host.shutdown().await.unwrap();
}
