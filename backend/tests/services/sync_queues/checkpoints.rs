use tokio::time::timeout;
use trakkin::{
    models::sync::{Operation, Protection, RecoveryRequest, RecoveryTarget},
    storage::sync::RunDetail,
};

use super::*;

async fn preview(h: &Harness, target: RecoveryTarget, protection: Protection) -> RunDetail {
    let store = &h.service.store;
    let queued = store
        .queue_recovery(
            OWNER_ID,
            RecoveryRequest {
                target,
                protection,
                include_removals: true,
            },
        )
        .await
        .unwrap();
    assert!(h.service.plan_next().await.unwrap());
    let detail = store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_ne!(
        detail.run.status,
        RunStatus::Failed,
        "{:?}",
        store.findings(OWNER_ID, Some(queued.run.id), None).await
    );
    detail
}

async fn apply(h: &Harness, detail: &RunDetail) {
    h.service
        .store
        .review(
            OWNER_ID,
            detail.run.id,
            detail.run.review_token,
            None,
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    while h.service.execute_next().await.unwrap() {}
    let done = h.service.store.run(OWNER_ID, detail.run.id).await.unwrap();
    assert_eq!(done.run.status, RunStatus::Completed, "{:?}", done.writes);
}

#[tokio::test]
async fn shared_history_restores_a_version_and_library_and_survives_retirement() {
    let h = Harness::scanned().await;
    let catalog = &h.service.catalog.store;
    let checkpoint = catalog
        .checkpoints(OWNER_ID, DESTINATION, None, 25)
        .await
        .unwrap()
        .remove(0);
    assert!(checkpoint.complete);
    assert!(
        catalog
            .checkpoints(Uuid::nil(), DESTINATION, None, 25)
            .await
            .unwrap()
            .is_empty()
    );
    h.scan().await;
    assert_eq!(
        catalog
            .versions(OWNER_ID, DESTINATION, "10", None, 25)
            .await
            .unwrap()
            .len(),
        1
    );
    *h.gateway.removals.lock().unwrap() = true;
    h.gateway
        .progress
        .lock()
        .unwrap()
        .extend([("10".to_owned(), 3), ("20".to_owned(), 4)]);
    let restore = preview(
        &h,
        RecoveryTarget::Library {
            source: DESTINATION,
            checkpoint: checkpoint.id,
        },
        Protection::None,
    )
    .await;
    assert_eq!(restore.writes.len(), 2);
    assert!(
        h.service
            .store
            .review(
                OWNER_ID,
                restore.run.id,
                Uuid::nil(),
                None,
                ReviewDecision::Approve
            )
            .await
            .is_err()
    );
    apply(&h, &restore).await;
    let repeated = preview(
        &h,
        RecoveryTarget::Library {
            source: DESTINATION,
            checkpoint: checkpoint.id,
        },
        Protection::None,
    )
    .await;
    assert!(repeated.writes.is_empty());
    let versions = catalog
        .versions(OWNER_ID, DESTINATION, "10", None, 25)
        .await
        .unwrap();
    assert_eq!(versions.len(), 3);
    assert_eq!(versions[1].valid_until, Some(versions[0].valid_from));
    let version = preview(
        &h,
        RecoveryTarget::Item {
            source: DESTINATION,
            key: "10".into(),
            revision: versions[1].valid_from,
            fields: Some([progress()].into()),
        },
        Protection::None,
    )
    .await;
    assert_eq!(version.writes.len(), 1);
    apply(&h, &version).await;
    assert_eq!(h.gateway.progress.lock().unwrap()["10"], 3);
    let target = catalog.target(DESTINATION).await.unwrap();
    catalog.retire(&target, "10").await.unwrap();
    let removed = catalog
        .retained_entries(OWNER_ID, DESTINATION, "anime 10", "", 10)
        .await
        .unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].document.key, "10");
    sqlx::query("UPDATE sources SET availability = 'removed' WHERE id = $1")
        .bind(DESTINATION)
        .execute(&h.database.pool())
        .await
        .unwrap();
    let retained = catalog
        .retained_entries(OWNER_ID, DESTINATION, "", "", 10)
        .await
        .unwrap();
    assert_eq!(retained.len(), 4);
    assert!(
        catalog
            .versions(Uuid::nil(), DESTINATION, "10", None, 10)
            .await
            .unwrap()
            .is_empty()
    );
    catalog.prune_history(30).await.unwrap();
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn undo_uses_confirmed_mutations_and_preserves_later_edits_and_ambiguous_results() {
    let h = Harness::scanned().await;
    let policy = h.save(policy(true)).await;
    let run = h.plan(&policy, false).await;
    while h.service.execute_next().await.unwrap() {}
    let result = h.service.store.run(OWNER_ID, run).await.unwrap();
    let changed = result
        .writes
        .iter()
        .filter(|w| w.outcome.as_deref() == Some("changed"))
        .collect::<Vec<_>>();
    assert_eq!(changed.len(), 2);
    let key = &changed[0].document.item_key;
    let store = &h.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    for n in [7, 5] {
        store.record(&target, &item(key, n)).await.unwrap();
    }
    let mut identified = item(&changed[1].document.item_key, 5);
    identified
        .addresses
        .push(ContentAddress::reference("example.other://learned/later"));
    store.record(&target, &identified).await.unwrap();
    let plan = preview(
        &h,
        RecoveryTarget::Run { id: run },
        Protection::UntilSourcesChange,
    )
    .await;
    assert_eq!(plan.writes.len(), 1);
    assert_eq!(
        plan.writes[0].document.item_key,
        changed[1].document.item_key
    );
    assert_eq!(
        plan.writes[0].document.locks[0]
            .baseline
            .as_ref()
            .unwrap()
            .value,
        Some(ItemValue::Count(5))
    );
    let stale = h.service.start(OWNER_ID, policy.id, false).await.unwrap();
    apply(&h, &plan).await;
    assert_eq!(
        h.service
            .store
            .run(OWNER_ID, stale.run.id)
            .await
            .unwrap()
            .run
            .status,
        RunStatus::Cancelled
    );
    assert_eq!(
        h.gateway.progress.lock().unwrap()[&changed[1].document.item_key],
        0
    );
    let checkpoints = store
        .checkpoints(OWNER_ID, DESTINATION, None, 20)
        .await
        .unwrap();
    assert_eq!(
        checkpoints.iter().filter(|c| c.run_id == Some(run)).count(),
        1
    );
    assert_eq!(
        checkpoints
            .iter()
            .filter(|c| c.run_id == Some(plan.run.id))
            .count(),
        1
    );

    let versions = store
        .versions(OWNER_ID, DESTINATION, key, None, 10)
        .await
        .unwrap();
    let gap = sqlx::query(
        "DELETE FROM catalog_item_versions
         WHERE source_id = $1 AND item_key = $2 AND valid_from = $3",
    )
    .bind(DESTINATION)
    .bind(key)
    .bind(versions[1].valid_from)
    .execute(&h.database.pool())
    .await
    .unwrap();
    assert_eq!(gap.rows_affected(), 1);
    let retry = preview(&h, RecoveryTarget::Run { id: run }, Protection::None).await;
    assert!(retry.writes.is_empty(), "{:?}", retry.writes);
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn runs_can_be_undone_one_after_another() {
    let h = Harness::scanned().await;
    let policy = h.save(policy(true)).await;
    let first = h.plan(&policy, false).await;
    while h.service.execute_next().await.unwrap() {}
    let store = &h.service.catalog.store;
    let source = store.target(SOURCE).await.unwrap();
    let result = h.service.store.run(OWNER_ID, first).await.unwrap();
    let mut writes = result.writes.iter();
    let changed = writes.find(|w| w.outcome.as_deref() == Some("changed"));
    let key = &changed.unwrap().document.item_key;
    store.record(&source, &item(key, 8)).await.unwrap();
    let second = h.plan(&policy, false).await;
    while h.service.execute_next().await.unwrap() {}
    assert_eq!(h.gateway.progress.lock().unwrap()[key], 8);
    for (run, restored) in [(second, 5), (first, 0)] {
        let undo = preview(&h, RecoveryTarget::Run { id: run }, Protection::None).await;
        apply(&h, &undo).await;
        assert_eq!(h.gateway.progress.lock().unwrap()[key], restored);
    }
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn approving_one_library_does_not_supersede_work_for_an_unselected_library() {
    let h = Harness::start().await;
    *h.gateway.removals.lock().unwrap() = true;
    catalog::seed_source(&h.database.pool(), SECOND_DESTINATION).await;
    sync::scan(
        &h.service.catalog,
        [SOURCE, DESTINATION, SECOND_DESTINATION],
    )
    .await;
    let mut draft = policy(false);
    draft.request.destinations.push(SECOND_DESTINATION);
    let original = h.save(draft).await;
    let run = h.plan(&original, false).await;
    while h.service.execute_next().await.unwrap() {}
    let undo = preview(&h, RecoveryTarget::Run { id: run }, Protection::None).await;
    let selected = undo
        .writes
        .iter()
        .find(|w| w.document.destination == DESTINATION)
        .unwrap();
    assert!(
        undo.writes
            .iter()
            .any(|w| w.document.destination == SECOND_DESTINATION)
    );
    let mut draft = policy(true);
    draft.name = "Independent destination".into();
    draft.request.destinations = vec![SECOND_DESTINATION];
    let other = h.save(draft).await;
    let queued = h.service.start(OWNER_ID, other.id, false).await.unwrap();
    let store = &h.service.store;
    store
        .review(
            OWNER_ID,
            undo.run.id,
            undo.run.review_token,
            Some(&[selected.id]),
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    assert_eq!(
        store.run(OWNER_ID, queued.run.id).await.unwrap().run.status,
        RunStatus::Queued
    );
    let protected: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM sync_catalogs
         JOIN recovery_catalogs USING (catalog)
         WHERE run_id = $1",
    )
    .bind(undo.run.id)
    .fetch_all(&h.database.pool())
    .await
    .unwrap();
    assert_eq!(protected, vec![DESTINATION]);
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn confirmed_source_removal_requires_separate_approval_and_is_reversible() {
    let h = Harness::start().await;
    *h.gateway.removals.lock().unwrap() = true;
    h.scan().await;
    let mut draft = policy(true);
    draft.request.rules.review_removals = true;
    let policy = h.save(draft).await;
    let source = h.service.catalog.store.target(SOURCE).await.unwrap();
    let mut removed = item("10", 0);
    removed.state.as_mut().unwrap().tracked = false;
    h.gateway
        .untracked
        .lock()
        .unwrap()
        .insert((SOURCE, "10".into()));
    h.service
        .catalog
        .store
        .record(&source, &removed)
        .await
        .unwrap();
    let run = h.plan(&policy, false).await;
    let store = &h.service.store;
    let detail = store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(detail.impact.entry_removals, 1, "{:?}", detail.writes);
    let id = detail
        .writes
        .iter()
        .find(|w| w.document.operation == Operation::Remove)
        .unwrap()
        .id;
    assert!(
        store
            .review(
                OWNER_ID,
                run,
                detail.run.review_token,
                None,
                ReviewDecision::Approve
            )
            .await
            .is_err()
    );
    assert!(
        store
            .review(
                OWNER_ID,
                run,
                detail.run.review_token,
                Some(&[id]),
                ReviewDecision::Approve
            )
            .await
            .is_err()
    );
    let ordinary = detail.writes.iter().find(|w| w.id != id).unwrap();
    for selection in [None, Some(vec![ordinary.id]), Some(vec![id, ordinary.id])] {
        assert!(
            store
                .review(
                    OWNER_ID,
                    run,
                    detail.run.review_token,
                    selection.as_deref(),
                    ReviewDecision::ConfirmRemoval
                )
                .await
                .is_err()
        );
    }
    store
        .review(
            OWNER_ID,
            run,
            detail.run.review_token,
            Some(&[id]),
            ReviewDecision::ConfirmRemoval,
        )
        .await
        .unwrap();
    assert!(h.service.execute_next().await.unwrap());
    let delivered = store.run(OWNER_ID, run).await.unwrap();
    let removal = delivered.writes.iter().find(|w| w.id == id).unwrap();
    assert_eq!(removal.outcome.as_deref(), Some("changed"), "{removal:?}");
    store.cancel(OWNER_ID, run).await.unwrap();
    let plan = preview(&h, RecoveryTarget::Run { id: run }, Protection::None).await;
    assert_eq!(plan.writes.len(), 1);
    assert_eq!(plan.writes[0].document.operation, Operation::Create);
    apply(&h, &plan).await;
    let undo = preview(
        &h,
        RecoveryTarget::Run { id: plan.run.id },
        Protection::UntilSourcesChange,
    )
    .await;
    assert_eq!(undo.impact.entry_removals, 1);
    let removal = &undo.writes[0];
    store
        .review(
            OWNER_ID,
            undo.run.id,
            undo.run.review_token,
            Some(&[removal.id]),
            ReviewDecision::ConfirmRemoval,
        )
        .await
        .unwrap();
    assert!(h.service.execute_next().await.unwrap());
    let locks = store.destination_locks(&[DESTINATION]).await.unwrap();
    let lock = &locks[&(DESTINATION, "10".to_owned())][0];
    assert_eq!(lock.value.field, Field::Tracking);
    assert_eq!(lock.value.value, Some(ItemValue::Flag(false)));
    assert_eq!(
        lock.baseline.as_ref().unwrap().value,
        Some(ItemValue::Flag(true))
    );
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn release_changes_preserve_the_outgoing_versions_until_retention_expires() {
    let h = Harness::scanned().await;
    let pool = h.database.pool();
    let store = &h.service.catalog.store;
    let original = store.target(DESTINATION).await.unwrap().artifact;
    let next = Uuid::new_v4();
    sqlx::query(
        r#"
INSERT INTO provider_installations (
    artifact_id, provider_id, version, platform, index_digest, binary_digest,
    metadata, automatic, installed_at
)
SELECT
    $1 AS artifact_id, provider_id, '2.0.0' AS version, platform, index_digest,
    binary_digest, metadata, automatic, installed_at
FROM provider_installations WHERE artifact_id = $2
"#,
    )
    .bind(next)
    .bind(original)
    .execute(&pool)
    .await
    .unwrap();
    let activate = |id| {
        sqlx::query("UPDATE providers SET artifact_id = $1 WHERE provider_id = $2")
            .bind(id)
            .bind(catalog::PROVIDER)
    };
    let checkpoints = || store.checkpoints(OWNER_ID, DESTINATION, None, 25);
    let versions = || store.versions(OWNER_ID, DESTINATION, "10", None, 25);
    let mut tx = pool.begin().await.unwrap();
    activate(next).execute(&mut *tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(checkpoints().await.unwrap().len(), 1);
    activate(next).execute(&pool).await.unwrap();
    let saved = checkpoints().await.unwrap();
    assert_eq!(saved.len(), 2);
    assert!(saved[0].complete);
    assert_eq!(saved[0].provider_version.as_deref(), Some("0.0.0"));
    let target = store.target(DESTINATION).await.unwrap();
    store.record(&target, &item("10", 3)).await.unwrap();
    activate(original).execute(&pool).await.unwrap();
    assert_eq!(
        checkpoints().await.unwrap()[0].provider_version.as_deref(),
        Some("2.0.0")
    );
    sqlx::query(
        "UPDATE catalog_item_versions
         SET superseded_at = current_timestamp - INTERVAL '40 days'",
    )
    .execute(&pool)
    .await
    .unwrap();
    store.prune_history(30).await.unwrap();
    let history = versions().await.unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[1].provider_version.as_deref(), Some("0.0.0"));
    assert_eq!(history[1].document.state, item("10", 0).state);
    sqlx::query(
        "UPDATE catalog_checkpoints
         SET captured_at = current_timestamp - INTERVAL '40 days'",
    )
    .execute(&pool)
    .await
    .unwrap();
    store.prune_history(30).await.unwrap();
    assert!(checkpoints().await.unwrap().is_empty());
    assert_eq!(versions().await.unwrap().len(), 1);
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn observations_wait_for_release_changes_but_not_for_update_checks() {
    let h = Harness::scanned().await;
    let pool = h.database.pool();
    let store = &h.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let observed = item("10", 3);
    for (update, waits) in [
        ("UPDATE providers SET last_update_error = 'offline'", false),
        ("UPDATE providers SET artifact_id = gen_random_uuid()", true),
    ] {
        let mut tx = pool.begin().await.unwrap();
        sqlx::query(update).execute(&mut *tx).await.unwrap();
        let recorded = timeout(Duration::from_secs(1), store.record(&target, &observed)).await;
        assert_eq!(recorded.is_err(), waits, "{update}");
        tx.rollback().await.unwrap();
    }
    h.database.shutdown().await.unwrap();
}
