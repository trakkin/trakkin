use tokio::time::timeout;
use trakkin::models::sync::{Protection, RecoveryRequest, RecoveryTarget};

use super::*;

async fn preview(harness: &Harness, target: RecoveryTarget, protection: Protection) -> RunDetail {
    let store = &harness.service.store;
    let request = RecoveryRequest {
        target,
        protection,
        include_removals: true,
    };
    let queued = store.queue_recovery(ADMIN_ID, request).await.unwrap();
    assert!(harness.service.plan_next().await.unwrap());
    let detail = harness.run(queued.run.id).await;
    assert_ne!(
        detail.run.status,
        RunStatus::Failed,
        "{:?}",
        store.findings(ADMIN_ID, Some(queued.run.id), None).await
    );
    detail
}

async fn undo(harness: &Harness, run: &RunDetail, protection: Protection) -> RunDetail {
    preview(harness, RecoveryTarget::Run { id: run.run.id }, protection).await
}

async fn apply(harness: &Harness, run: &RunDetail) {
    harness.approve(run).await.unwrap();
    let done = harness.deliver(run).await;
    assert_eq!(done.run.status, RunStatus::Completed, "{:?}", done.writes);
}

fn changed(run: &RunDetail) -> Vec<&str> {
    let writes = run.writes.iter();
    writes
        .filter(|write| write.outcome.as_deref() == Some("changed"))
        .map(|write| write.document.item_key.as_str())
        .collect()
}

#[tokio::test]
async fn a_version_and_a_library_can_be_restored_until_their_history_expires() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let versions = async || {
        let versions = store.versions(ADMIN_ID, DESTINATION, "10", None, 25).await;
        versions.unwrap()
    };
    let checkpoints = |user| store.checkpoints(user, DESTINATION, None, 25);
    let checkpoint = checkpoints(ADMIN_ID).await.unwrap().remove(0);
    assert!(checkpoint.complete);
    assert!(checkpoints(Uuid::nil()).await.unwrap().is_empty());
    harness.scan().await;
    assert_eq!(versions().await.len(), 1);

    *harness.gateway.removals.lock().unwrap() = true;
    harness.gateway.set_progress(["10"], 3);
    harness.gateway.set_progress(["20"], 4);
    let library = || RecoveryTarget::Library {
        library_id: DESTINATION,
        checkpoint: checkpoint.id,
    };
    let restore = preview(&harness, library(), Protection::None).await;
    assert_eq!(restore.writes.len(), 2);
    let runs = &harness.service.store;
    let (run, decision) = (restore.run.id, ReviewDecision::Approve);
    let outdated = runs.review(ADMIN_ID, run, Uuid::nil(), None, decision);
    assert!(outdated.await.is_err());
    apply(&harness, &restore).await;
    let repeated = preview(&harness, library(), Protection::None).await;
    assert!(repeated.writes.is_empty());

    let saved = versions().await;
    assert_eq!(saved.len(), 3);
    assert_eq!(saved[1].valid_until, Some(saved[0].valid_from));
    let version = RecoveryTarget::Item {
        library_id: DESTINATION,
        key: "10".into(),
        revision: saved[1].valid_from,
        fields: Some([progress()].into()),
    };
    let version = preview(&harness, version, Protection::None).await;
    assert_eq!(version.writes.len(), 1);
    apply(&harness, &version).await;
    assert_eq!(harness.gateway.progress(DESTINATION, "10"), 3);

    // Removed items and libraries keep their history.
    let target = store.target(DESTINATION).await.unwrap();
    store.retire(&target, "10").await.unwrap();
    let retained = async |search| {
        let entries = store.retained_entries(ADMIN_ID, DESTINATION, search, "", 10);
        let keys = entries
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.document.key);
        keys.collect::<Vec<_>>()
    };
    assert_eq!(retained("anime 10").await, ["10"]);
    sqlx::query("UPDATE libraries SET availability = 'removed' WHERE id = $1")
        .bind(DESTINATION)
        .execute(&harness.database.pool)
        .await
        .unwrap();
    assert_eq!(retained("").await.len(), 4);
    let foreign = store.versions(Uuid::nil(), DESTINATION, "10", None, 10);
    assert!(foreign.await.unwrap().is_empty());
}

#[tokio::test]
async fn undo_reverts_confirmed_changes_but_not_later_edits_or_unclear_results() {
    let harness = Harness::scanned().await;
    let policy = harness.save(policy(true)).await;
    let run = harness.plan(&policy, false).await;
    let run = harness.deliver(&run).await;
    let [edited, kept] = changed(&run)[..] else {
        panic!("expected two confirmed changes")
    };
    for count in [7, 5] {
        harness.record(DESTINATION, &item(edited, count)).await;
    }
    let mut identified = item(kept, 5);
    let learned = ContentAddress::reference("example.other://learned/later");
    identified.addresses.push(learned);
    harness.record(DESTINATION, &identified).await;
    let plan = undo(&harness, &run, Protection::UntilSourcesChange).await;
    assert_eq!(plan.writes.len(), 1);
    let write = &plan.writes[0].document;
    assert_eq!(write.item_key, kept);
    let baseline = write.locks[0].baseline.as_ref().unwrap();
    assert_eq!(baseline.value, Some(ItemValue::Count(5)));
    let queued = harness.service.start(ADMIN_ID, policy.id, false).await;
    apply(&harness, &plan).await;
    let queued = harness.run(queued.unwrap().run.id).await;
    assert_eq!(queued.run.status, RunStatus::Cancelled);
    assert_eq!(harness.gateway.progress(DESTINATION, kept), 0);

    let store = &harness.service.catalog.store;
    let checkpoints = store.checkpoints(ADMIN_ID, DESTINATION, None, 20).await;
    let runs = checkpoints.unwrap();
    let runs = runs.iter().filter_map(|checkpoint| checkpoint.run_id);
    assert!(runs.eq([plan.run.id, run.run.id]));

    // Without the version in between, an edit could have been missed.
    let versions = store.versions(ADMIN_ID, DESTINATION, edited, None, 10);
    let missing = versions.await.unwrap()[1].valid_from;
    let gap = sqlx::query(
        r#"
DELETE FROM catalog_item_versions
WHERE library_id = $1 AND item_key = $2 AND valid_from = $3
"#,
    )
    .bind(DESTINATION)
    .bind(edited)
    .bind(missing)
    .execute(&harness.database.pool)
    .await
    .unwrap();
    assert_eq!(gap.rows_affected(), 1);
    let retry = undo(&harness, &run, Protection::None).await;
    assert!(retry.writes.is_empty(), "{:?}", retry.writes);
}

#[tokio::test]
async fn runs_can_be_undone_one_after_another() {
    let harness = Harness::scanned().await;
    let policy = harness.save(policy(true)).await;
    let first = harness.plan(&policy, false).await;
    let first = harness.deliver(&first).await;
    let key = changed(&first)[0];
    harness.record(SOURCE, &item(key, 8)).await;
    let second = harness.plan(&policy, false).await;
    harness.deliver(&second).await;
    assert_eq!(harness.gateway.progress(DESTINATION, key), 8);
    for (run, restored) in [(&second, 5), (&first, 0)] {
        let plan = undo(&harness, run, Protection::None).await;
        apply(&harness, &plan).await;
        assert_eq!(harness.gateway.progress(DESTINATION, key), restored);
    }
}

#[tokio::test]
async fn approving_one_library_keeps_the_work_queued_for_another() {
    let harness = Harness::start().await;
    *harness.gateway.removals.lock().unwrap() = true;
    catalog::seed_library(&harness.database.pool, SECOND_DESTINATION).await;
    harness.scan().await;
    sync::scan(&harness.service.catalog, [SECOND_DESTINATION]).await;
    let mut draft = policy(false);
    draft.route.destinations.push(SECOND_DESTINATION);
    let both = harness.save(draft).await;
    let run = harness.plan(&both, false).await;
    harness.deliver(&run).await;
    let plan = undo(&harness, &run, Protection::None).await;
    let write = |library| {
        let mut writes = plan.writes.iter();
        writes.find(|write| write.document.destination == library)
    };
    let selected = write(DESTINATION).unwrap().id;
    assert!(write(SECOND_DESTINATION).is_some());

    let mut draft = policy(true);
    draft.name = "Independent destination".into();
    draft.route.destinations = vec![SECOND_DESTINATION];
    let other = harness.save(draft).await;
    let queued = harness.service.start(ADMIN_ID, other.id, false).await;
    harness
        .review(&plan, Some(&[selected]), ReviewDecision::Approve)
        .await
        .unwrap();
    let queued = harness.run(queued.unwrap().run.id).await;
    assert_eq!(queued.run.status, RunStatus::Queued);
    let protected = sqlx::query_scalar::<_, Uuid>(
        r#"
SELECT id FROM sync_catalogs
JOIN recovery_catalogs USING (catalog)
WHERE run_id = $1
"#,
    )
    .bind(plan.run.id)
    .fetch_all(&harness.database.pool)
    .await
    .unwrap();
    assert_eq!(protected, [DESTINATION]);
}

#[tokio::test]
async fn a_removal_needs_its_own_approval_and_can_be_undone() {
    let harness = Harness::start().await;
    *harness.gateway.removals.lock().unwrap() = true;
    harness.scan().await;
    let mut draft = policy(true);
    draft.route.rules.review_removals = true;
    let policy = harness.save(draft).await;
    let mut removed = item("10", 0);
    removed.state.as_mut().unwrap().tracked = false;
    let untracked = (SOURCE, "10".into());
    harness.gateway.untracked.lock().unwrap().insert(untracked);
    harness.record(SOURCE, &removed).await;
    let run = harness.plan(&policy, false).await;
    assert_eq!(run.impact.entry_removals, 1, "{:?}", run.writes);
    let (removals, others) = run
        .writes
        .iter()
        .partition::<Vec<_>, _>(|write| write.document.operation == Operation::Remove);
    let (removal, other) = (removals[0].id, others[0].id);
    for (writes, decision) in [
        (None, ReviewDecision::Approve),
        (Some(vec![removal]), ReviewDecision::Approve),
        (None, ReviewDecision::ConfirmRemoval),
        (Some(vec![other]), ReviewDecision::ConfirmRemoval),
        (Some(vec![removal, other]), ReviewDecision::ConfirmRemoval),
    ] {
        let review = harness.review(&run, writes.as_deref(), decision).await;
        assert!(review.is_err());
    }
    let confirm = async |run: &RunDetail, removal| {
        let decision = ReviewDecision::ConfirmRemoval;
        let review = harness.review(run, Some(&[removal]), decision).await;
        review.unwrap();
        assert!(harness.service.execute_next().await.unwrap());
    };
    confirm(&run, removal).await;
    let delivered = harness.run(run.run.id).await;
    let mut writes = delivered.writes.iter();
    let write = writes.find(|write| write.id == removal).unwrap();
    assert_eq!(write.outcome.as_deref(), Some("changed"), "{write:?}");
    let store = &harness.service.store;
    store.cancel(ADMIN_ID, run.run.id).await.unwrap();

    let restore = undo(&harness, &run, Protection::None).await;
    assert_eq!(restore.writes.len(), 1);
    assert_eq!(restore.writes[0].document.operation, Operation::Create);
    apply(&harness, &restore).await;
    let again = undo(&harness, &restore, Protection::UntilSourcesChange).await;
    assert_eq!(again.impact.entry_removals, 1);
    confirm(&again, again.writes[0].id).await;
    let locks = store.destination_locks(&[DESTINATION]).await.unwrap();
    let lock = &locks[&(DESTINATION, "10".to_owned())][0];
    assert_eq!(lock.value.field, Field::Tracking);
    assert_eq!(lock.value.value, Some(ItemValue::Flag(false)));
    let baseline = lock.baseline.as_ref().unwrap();
    assert_eq!(baseline.value, Some(ItemValue::Flag(true)));
}

#[tokio::test]
async fn a_new_provider_release_saves_the_library_until_retention_expires() {
    let harness = Harness::scanned().await;
    let pool = &harness.database.pool;
    let store = &harness.service.catalog.store;
    let original = store.target(DESTINATION).await.unwrap().artifact;
    let next = providers::seed_release(pool, original, "2.0.0", b"").await;
    let activate = |id| {
        sqlx::query("UPDATE providers SET artifact_id = $1 WHERE provider_id = $2")
            .bind(id)
            .bind(catalog::PROVIDER)
    };
    let checkpoints = || store.checkpoints(ADMIN_ID, DESTINATION, None, 25);
    let versions = || store.versions(ADMIN_ID, DESTINATION, "10", None, 25);
    let mut transaction = pool.begin().await.unwrap();
    activate(next).execute(&mut *transaction).await.unwrap();
    transaction.rollback().await.unwrap();
    assert_eq!(checkpoints().await.unwrap().len(), 1);
    activate(next).execute(pool).await.unwrap();
    let saved = checkpoints().await.unwrap();
    assert_eq!(saved.len(), 2);
    assert!(saved[0].complete);
    assert_eq!(
        saved[0].provider_version.as_deref(),
        Some(providers::VERSION)
    );
    harness.record(DESTINATION, &item("10", 3)).await;
    activate(original).execute(pool).await.unwrap();
    let saved = checkpoints().await.unwrap();
    assert_eq!(saved[0].provider_version.as_deref(), Some("2.0.0"));

    harness
        .execute(
            r#"
UPDATE catalog_item_versions
SET superseded_at = current_timestamp - INTERVAL '40 days'
"#,
        )
        .await;
    store.prune_history(30).await.unwrap();
    let history = versions().await.unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(
        history[1].provider_version.as_deref(),
        Some(providers::VERSION)
    );
    assert_eq!(history[1].document.state, item("10", 0).state);
    harness
        .execute(
            "UPDATE catalog_checkpoints SET captured_at = current_timestamp - INTERVAL '40 days'",
        )
        .await;
    store.prune_history(30).await.unwrap();
    assert!(checkpoints().await.unwrap().is_empty());
    assert_eq!(versions().await.unwrap().len(), 1);
}

#[tokio::test]
async fn observations_wait_for_a_release_change_but_not_for_an_update_check() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let observed = item("10", 3);
    for (update, waits) in [
        ("UPDATE providers SET last_update_error = 'offline'", false),
        ("UPDATE providers SET artifact_id = gen_random_uuid()", true),
    ] {
        let mut transaction = harness.database.pool.begin().await.unwrap();
        sqlx::query(update)
            .execute(&mut *transaction)
            .await
            .unwrap();
        let recorded = timeout(Duration::from_secs(1), store.record(&target, &observed)).await;
        assert_eq!(recorded.is_err(), waits, "{update}");
        transaction.rollback().await.unwrap();
    }
}
