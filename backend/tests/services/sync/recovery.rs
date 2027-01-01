use std::fs::File;

use trakkin::{
    runtime::dump,
    services::operations::OperationsService,
    storage::{connections::ConnectionMasterKey, database::DatabaseRuntime},
};
use trakkin_fixtures::git::GitServer;

use super::*;
use crate::support::{database::prepared_directory, mappings::Followed};

#[tokio::test]
async fn a_restore_cancels_old_plans_but_keeps_changes_that_may_have_been_sent() {
    let directory = prepared_directory().await;
    let root = directory.path();
    let database = DatabaseRuntime::start(root).await.unwrap();
    let pool = database.pool();
    catalog::seed(&pool).await;
    let gateway = Arc::new(Fixture::default());
    let service = sync::open(&pool, root, gateway.clone()).await;
    let server = GitServer::open(root).await;
    let original = server.commit("example.private://a <=> other.private://b");
    let original = original.await;
    let followed = Followed::connect(service.preview.mappings.clone(), server).await;
    followed.check_after(0).await;
    mappings::save(&followed.store, "third.private://a <=> fourth.private://b").await;
    let query = mappings::mapping_query();
    let saved_mappings = followed.store.query(query.clone()).await.unwrap();

    sync::scan(&service.catalog, [SOURCE, DESTINATION]).await;
    let saved = service.save_policy(OWNER_ID, None, policy(true)).await;
    let saved = saved.unwrap();
    let mode = LockMode::UntilSourcesChange;
    let lock = service.put_lock(OWNER_ID, DESTINATION, "40", mode, progress());
    lock.await.unwrap();
    let run = service.start(OWNER_ID, saved.id, false).await.unwrap();
    let run = run.run.id;
    assert!(service.plan_next().await.unwrap());
    let store = &service.store;
    let lease = store.claim_delivery().await.unwrap().unwrap();
    let sent = store.claim_writes(&lease, 1).await.unwrap().remove(0);
    let dispatched = store.mark_dispatched(&lease, &[sent.id], &[]).await;
    assert_eq!(dispatched.unwrap().attempts.len(), 1);
    let scans = &service.catalog.store;
    let scan = scans.queue(OWNER_ID, SOURCE).await.unwrap();
    scans.claim().await.unwrap().unwrap();
    let target = scans.target(SOURCE).await.unwrap();
    let partial = Some(ScanStatus::Partial);
    let page = [item("10", 5)];
    let saved_page = scans.put_page(&target, scan.id, &page, &[], partial);
    saved_page.await.unwrap();

    let file = root.join("trakkin.dump");
    let output = File::create(&file).unwrap();
    dump::create(root, output).await.unwrap();
    database.shutdown().await.unwrap();
    gateway.set_progress([sent.document.item_key.as_str()], 5);
    let next = followed
        .server
        .commit("example.private://a <=> other.private://c")
        .await;
    let master_key = ConnectionMasterKey::new([7; 32]);
    dump::restore(root, File::open(&file).unwrap(), &master_key)
        .await
        .unwrap();
    let database = DatabaseRuntime::start(root).await.unwrap();
    let pool = database.pool();
    let service = sync::open(&pool, root, gateway.clone()).await;

    let operations = OperationsService::new(pool.clone());
    let mut libraries = operations.libraries(OWNER_ID).await.unwrap().into_iter();
    let destination = libraries.find(|library| library.source_id == DESTINATION);
    let destination = destination.unwrap();
    assert!(destination.restore_pending);
    assert!(destination.last_complete_at.is_some());
    assert!(destination.oldest_uncertain_at.is_some());
    assert!(destination.oldest_queued_at.is_none());
    let store = &service.store;
    let result = store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(result.run.status, RunStatus::Failed);
    assert_eq!(result.writes.len(), 3);
    for write in result.writes {
        let expected = if write.id == sent.id {
            (WriteStatus::Uncertain, 1)
        } else {
            (WriteStatus::Blocked, 0)
        };
        assert_eq!((write.status, write.attempts), expected);
    }
    let paused = store.policy(OWNER_ID, saved.id).await.unwrap();
    assert!(!paused.draft.enabled);
    assert!(store.claim_delivery().await.unwrap().is_none());
    assert_eq!(store.locks(DESTINATION, "40").await.unwrap().len(), 1);
    let scans = &service.catalog.store;
    assert!(scans.target(SOURCE).await.is_err());
    let scan = scans.latest(OWNER_ID, SOURCE).await.unwrap().unwrap();
    assert_eq!(scan.status, ScanStatus::Partial);

    let store = service.preview.mappings.clone();
    assert_eq!(store.query(query).await.unwrap(), saved_mappings);
    let followed = followed.with_store(store);
    assert_eq!(followed.state().await.revision, Some(original));
    followed.check_after(2).await;
    assert_eq!(followed.state().await.revision, Some(next));

    sqlx::query("UPDATE connections SET status = 'ready'")
        .execute(&pool)
        .await
        .unwrap();
    let enable = || service.save_policy(OWNER_ID, None, policy(true));
    assert!(enable().await.is_err());
    let (store, action) = (&service.store, AttemptAction::CheckAgain);
    let check = store.resolve_attempt(OWNER_ID, run, sent.id, 1, action);
    check.await.unwrap();
    assert!(service.execute_next().await.unwrap());
    let recovered = store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(count(&recovered, WriteStatus::Applied), 1);
    assert!(gateway.batches().is_empty());
    sync::scan(&service.catalog, [SOURCE, DESTINATION]).await;
    enable().await.unwrap();
}
