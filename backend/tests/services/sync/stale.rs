use trakkin::{error::ApplicationError, models::catalog::Extent, storage::sync::Lock};

use super::*;

/// Starts with the same progress in both libraries.
async fn matching_libraries() -> Harness {
    let harness = Harness::start().await;
    harness.gateway.set_progress(["10", "20", "30", "40"], 5);
    harness.scan().await;
    harness
}

async fn plan_due(harness: &Harness) -> RunDetail {
    let store = &harness.service.store;
    store.schedule_source_changes().await.unwrap();
    let updated = sqlx::query(
        r#"
UPDATE sync_policies SET pending_at = current_timestamp
WHERE pending_at IS NOT NULL
"#,
    )
    .execute(&harness.database.pool)
    .await
    .unwrap();
    assert_eq!(updated.rows_affected(), 1);
    assert!(store.queue_due().await.unwrap());
    let page = store.runs(ADMIN_ID, None, None, None).await.unwrap();
    assert!(harness.service.plan_next().await.unwrap());
    harness.run(page.runs[0].id).await
}

async fn lock(harness: &Harness, key: &str, mode: LockMode) -> Result<Lock, ApplicationError> {
    let service = &harness.service;
    service
        .put_lock(ADMIN_ID, DESTINATION, key, mode, progress())
        .await
}

fn extended(key: &str, count: u32, extent: u32) -> Item {
    Item {
        extents: vec![Extent {
            axis: "episode".into(),
            count: extent,
            complete: true,
        }],
        ..item(key, count)
    }
}

fn dated(key: &str) -> Item {
    let mut item = item(key, 5);
    item.state.as_mut().unwrap().fields[0].changed_at = Some(12);
    item
}

#[tokio::test]
async fn a_repair_does_not_hide_the_failed_scan_and_runs_wait_for_it() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let store = &service.catalog.store;
    let saved = harness.save(policy(true)).await;
    let scan = store.queue(ADMIN_ID, SOURCE).await.unwrap();
    store.claim().await.unwrap().unwrap();
    let error = ApplicationError::internal("fixture interrupted");
    store.fail(scan.id, &error).await.unwrap();
    let repair = store.queue(ADMIN_ID, SOURCE).await.unwrap();
    assert!(repair.last_complete_at.is_some());
    let activity = ActivityStore::new(harness.database.pool.clone());
    let attention = activity
        .page(ADMIN_ID, TimelineFilter::Attention, None, None, None)
        .await
        .unwrap();
    assert!(attention.events.iter().any(|event| {
        event.library_id == Some(SOURCE) && event.summary.as_deref() == Some("fixture interrupted")
    }));
    let run = service.start(ADMIN_ID, saved.id, false).await.unwrap();
    assert!(!service.plan_next().await.unwrap());
    assert!(service.catalog.scan_next().await.unwrap());
    assert!(service.plan_next().await.unwrap());
    let run = harness.run(run.run.id).await;
    assert_eq!(run.run.status, RunStatus::Applying);
}

#[tokio::test]
async fn sources_that_commit_in_reverse_order_are_both_noticed() {
    let harness = Harness::start().await;
    let pool = &harness.database.pool;
    let store = &harness.service.store;
    catalog::seed_library(pool, SECOND_SOURCE).await;
    let mut draft = policy(true);
    draft.route.sources.push(SECOND_SOURCE);
    let saved = harness.save(draft).await;
    let noticed = async || {
        store.schedule_source_changes().await.unwrap();
        let policy = store.policy(ADMIN_ID, saved.id).await.unwrap();
        harness
            .execute("UPDATE sync_policies SET pending_at = NULL, pending_trigger = NULL")
            .await;
        policy.next_run_at.is_some()
    };
    noticed().await;
    let mut earlier = pool.begin().await.unwrap();
    sqlx::query("UPDATE catalog_library_updates SET revision = revision + 1 WHERE library_id = $1")
        .bind(SOURCE)
        .execute(&mut *earlier)
        .await
        .unwrap();
    harness.record(SECOND_SOURCE, &item("20", 3)).await;
    assert!(noticed().await);
    assert!(!noticed().await);
    earlier.commit().await.unwrap();
    assert!(noticed().await);
}

#[tokio::test]
async fn an_outdated_change_is_planned_again_without_stopping_the_policy() {
    for review in [false, true] {
        let harness = Harness::scanned().await;
        let mut draft = policy(true);
        draft.review = review;
        let saved = harness.save(draft).await;
        let run = harness.plan(&saved, false).await;
        assert_eq!(run.writes.len(), 4);
        for observed in [item("10", 7), dated("20")] {
            harness.record(SOURCE, &observed).await;
        }
        if review {
            harness.approve(&run).await.unwrap();
        }
        let after = harness.deliver(&run).await;
        for write in &after.writes {
            let outdated = write.document.item_key == "10";
            assert_eq!(write.status == WriteStatus::Cancelled, outdated);
            assert_eq!(write.attempts, i32::from(!outdated));
        }
        harness
            .execute("UPDATE sync_policies SET pending_at = NULL, pending_trigger = NULL")
            .await;
        harness
            .execute("UPDATE sync_policy_libraries SET retry_at = current_timestamp")
            .await;
        let store = &harness.service.store;
        assert!(store.queue_due().await.unwrap());
        assert!(harness.service.plan_next().await.unwrap());
        let page = store.runs(ADMIN_ID, Some(saved.id), None, None).await;
        let next = harness.run(page.unwrap().runs[0].id).await;
        let status = if review {
            RunStatus::AwaitingReview
        } else {
            RunStatus::Applying
        };
        assert_eq!(next.run.status, status);
        let mut writes = next.writes.iter();
        let replanned = writes.find(|write| write.document.item_key == "10");
        let fields = &replanned.unwrap().document.fields;
        assert_eq!(fields[0].value, Some(ItemValue::Count(7)));
    }
}

#[tokio::test]
async fn a_source_change_replans_only_the_affected_items() {
    let harness = matching_libraries().await;
    let saved = harness.save(policy(true)).await;
    let replan = async |changes: &[(Uuid, Item)]| {
        for (library, item) in changes {
            harness.record(*library, item).await;
        }
        let run = plan_due(&harness).await;
        let coverage = run.coverage.as_ref().unwrap();
        ((coverage.items, coverage.incremental), run)
    };
    let (coverage, initial) = replan(&[]).await;
    assert_eq!(coverage, (8, false));
    assert_eq!(initial.run.status, RunStatus::Completed);
    let (coverage, delta) = replan(&[(SOURCE, dated("10"))]).await;
    assert_eq!(coverage, (2, true));
    assert_eq!(delta.run.trigger, RunTrigger::SourceChange);
    assert!(delta.writes.is_empty());
    let (coverage, _) = replan(&[(SOURCE, extended("30", 5, 10))]).await;
    assert_eq!(coverage, (8, false));

    let changes = [(DESTINATION, item("20", 0)), (SOURCE, item("10", 7))];
    let (coverage, delta) = replan(&changes).await;
    assert_eq!(coverage, (4, true));
    let request = &saved.draft.route;
    let full = harness.service.preview_sync(ADMIN_ID, request).await;
    let full = full.unwrap();
    assert_eq!((delta.writes.len(), full.writes.len()), (2, 2));
    for write in delta.writes {
        let mut writes = full.writes.iter();
        let expected = writes.find(|other| other.item_key == write.document.item_key);
        let expected = expected.unwrap();
        assert_eq!(write.document.fields, expected.fields);
        assert_eq!(write.document.contributors, expected.contributors);
    }
}

#[tokio::test]
async fn a_change_hidden_by_a_lock_is_found_once_the_lock_is_gone() {
    let harness = matching_libraries().await;
    lock(&harness, "10", LockMode::Permanent).await.unwrap();
    harness.record(SOURCE, &item("10", 7)).await;
    harness.save(policy(true)).await;
    let locked = plan_due(&harness).await;
    assert_eq!(locked.run.status, RunStatus::Completed);
    assert!(locked.writes.is_empty());
    let store = &harness.service.store;
    store.unlock(DESTINATION, "10", &progress()).await.unwrap();
    harness.record(SOURCE, &item("20", 6)).await;
    let unlocked = plan_due(&harness).await;
    assert_eq!(unlocked.run.trigger, RunTrigger::SourceChange);
    assert!(!unlocked.coverage.unwrap().incremental);
    let keys = unlocked
        .writes
        .iter()
        .map(|write| write.document.item_key.as_str());
    assert_eq!(keys.collect::<BTreeSet<_>>(), ["10", "20"].into());
}

#[tokio::test]
async fn a_new_competing_match_only_revokes_its_own_change() {
    let harness = Harness::scanned().await;
    let saved = harness.save(policy(true)).await;
    let run = harness.plan(&saved, false).await;
    let competitor = Item {
        key: "new".into(),
        ..item("10", 5)
    };
    harness.record(DESTINATION, &competitor).await;
    let result = harness.deliver(&run).await;
    assert_eq!(result.writes.len(), 4);
    for write in result.writes {
        assert_eq!(write.attempts, i32::from(write.document.item_key != "10"));
    }
}

#[tokio::test]
async fn skipping_with_a_lock_keeps_the_current_value_until_the_proposed_one_changes() {
    let harness = Harness::scanned().await;
    let saved = harness.save(policy(true)).await;
    let run = harness.plan(&saved, true).await;
    let write = &run.writes[0];
    let mode = LockMode::UntilSourcesChange;
    let decision = ReviewDecision::SkipAndLock { mode };
    let result = harness.review(&run, Some(&[write.id]), decision).await;
    let mut writes = result.unwrap().writes.into_iter();
    let skipped = writes.find(|other| other.id == write.id).unwrap();
    assert_eq!(skipped.status, WriteStatus::Skipped);
    let store = &harness.service.store;
    let locks = store.locks(DESTINATION, &write.document.item_key).await;
    let locks = locks.unwrap();
    assert_eq!(locks.len(), 1);
    assert!(matches!(locks[0].mode, LockMode::UntilSourcesChange));
    assert_eq!(locks[0].value.value, write.document.before[0].value);
    assert_eq!(locks[0].baseline.as_ref(), write.document.fields.first());
}

#[tokio::test]
async fn approving_everything_skips_an_item_that_left_the_destination() {
    let harness = Harness::scanned().await;
    let saved = harness.save(policy(true)).await;
    let run = harness.plan(&saved, true).await;
    assert_eq!(run.writes.len(), 4);
    let missing = &run.writes[0];
    sqlx::query("DELETE FROM catalog_items WHERE library_id = $1 AND item_key = $2")
        .bind(DESTINATION)
        .bind(&missing.document.item_key)
        .execute(&harness.database.pool)
        .await
        .unwrap();
    let selected = [missing.id];
    let selected = harness.review(&run, Some(&selected), ReviewDecision::Approve);
    assert!(selected.await.is_err());
    let after = harness.approve(&run).await.unwrap();
    assert_eq!(after.run.status, RunStatus::Applying);
    for write in &after.writes {
        let status = if write.id == missing.id {
            WriteStatus::Cancelled
        } else {
            WriteStatus::Queued
        };
        assert_eq!(write.status, status);
    }
}

#[tokio::test]
async fn a_change_to_what_was_reviewed_is_never_sent() {
    for change in [
        "effects", "profile", "state", "extent", "account", "excluded", "mapping", "lock",
        "planner",
    ] {
        let harness = Harness::scanned().await;
        let service = &harness.service;
        let pool = &harness.database.pool;
        let saved = harness.save(policy(true)).await;
        let run = harness.plan(&saved, true).await;
        let approve = async |run: &RunDetail, key| {
            let mut writes = run.writes.iter();
            let write = writes.find(|write| write.document.item_key == key);
            let writes = [write.unwrap().id];
            harness
                .review(run, Some(&writes), ReviewDecision::Approve)
                .await
        };
        // One approval comes before the change and one after it.
        let run = approve(&run, "10").await.unwrap();
        match change {
            "effects" => *harness.gateway.drift.lock().unwrap() = true,
            "profile" => {
                *harness.gateway.drift.lock().unwrap() = true;
                sync::scan(&service.catalog, [DESTINATION]).await;
            }
            "state" => {
                for key in ["10", "20"] {
                    harness.record(DESTINATION, &item(key, 3)).await;
                }
            }
            "extent" => {
                for key in ["10", "20"] {
                    harness.record(DESTINATION, &extended(key, 0, 7)).await;
                }
            }
            "account" => {
                sqlx::query("UPDATE accounts SET provider_key_value = 'another' WHERE id = $1")
                    .bind(catalog::account_id(SOURCE))
                    .execute(pool)
                    .await
                    .unwrap();
            }
            "excluded" => {
                sqlx::query("UPDATE libraries SET included = FALSE WHERE id = $1")
                    .bind(SOURCE)
                    .execute(pool)
                    .await
                    .unwrap();
            }
            "mapping" => {
                let records = ["10", "20"]
                    .map(|key| format!("example.tracker://media/{key} <=> another://thing/{key}"));
                mappings::save(&service.preview.mappings, records.join("\n\n")).await;
            }
            "lock" => {
                for key in ["10", "20"] {
                    lock(&harness, key, LockMode::Permanent).await.unwrap();
                }
            }
            "planner" => {
                let statement = r#"
UPDATE sync_runs SET
    content_evidence = jsonb_set(content_evidence, '{planner_revision}', '0')
"#;
                harness.execute(statement).await;
            }
            _ => unreachable!(),
        }
        let _ = approve(&run, "20").await;
        let after = harness.deliver(&run).await;
        for write in after.writes {
            assert_eq!(write.attempts, 0, "{change}: {write:?}");
        }
        assert!(harness.gateway.batches().is_empty(), "{change}");
    }
}

#[tokio::test]
async fn a_source_that_stopped_reporting_a_field_gives_a_lock_no_baseline() {
    let harness = Harness::scanned().await;
    harness.save(policy(true)).await;
    sqlx::query(
        r#"
UPDATE catalog_library_updates
SET
    profile
    = jsonb_set(profile, '{capabilityProfiles,0,fields}', '[]'),
    revision = revision + 1
WHERE library_id = $1
"#,
    )
    .bind(SOURCE)
    .execute(&harness.database.pool)
    .await
    .unwrap();
    let before = harness.gateway.descriptions();
    let locked = lock(&harness, "10", LockMode::UntilSourcesChange).await;
    assert!(locked.is_err());
    assert_eq!(harness.gateway.descriptions(), before);
}

#[tokio::test]
async fn progress_made_before_delivery_revokes_the_status_derived_from_it() {
    let harness = Harness::scanned().await;
    let mut draft = policy(true);
    draft.route.rules.derive_status = true;
    let policy = harness.save(draft).await;
    let run = harness.plan(&policy, false).await;
    for write in &run.writes {
        assert_eq!(write.document.fields.len(), 2);
        harness
            .gateway
            .set_progress([write.document.item_key.as_str()], 5);
    }
    let result = harness.deliver(&run).await;
    assert_eq!(count(&result, WriteStatus::Cancelled), result.writes.len());
    assert!(harness.gateway.batches().is_empty());
}

#[tokio::test]
async fn a_lock_finds_its_source_value_through_a_chain_of_mappings() {
    let harness = matching_libraries().await;
    let copy = Item {
        key: "10".into(),
        ..item("copy", 1)
    };
    harness.record(DESTINATION, &copy).await;
    let records = [
        "example.tracker://media/10 :: episode(episode=1..) \
         <=> example.bridge://series/1 :: episode(episode=1..)",
        "example.bridge://series/1 :: episode(episode=1..) \
         <=> example.tracker://media/copy :: episode(episode=1..)",
    ];
    mappings::save(&harness.service.preview.mappings, records.join("\n\n")).await;
    harness.save(policy(true)).await;
    let lock = lock(&harness, "10", LockMode::UntilSourcesChange).await;
    let baseline = lock.unwrap().baseline.unwrap();
    assert_eq!(baseline.value, Some(ItemValue::Count(5)));
}

#[tokio::test]
async fn a_lock_needs_a_source_value_and_blocks_an_edit_once_that_changes() {
    let harness = Harness::start().await;
    harness.gateway.set_progress(["10"], 5);
    harness.scan().await;
    let service = &harness.service;
    let mode = LockMode::UntilSourcesChange;
    assert!(lock(&harness, "10", mode).await.is_err());
    harness.save(policy(true)).await;
    let baseline = lock(&harness, "10", mode).await.unwrap().baseline;
    assert_eq!(baseline.unwrap().value, Some(ItemValue::Count(5)));
    let edit = Edit {
        fields: vec![value(progress(), ItemValue::Count(4))],
        lock: Some(mode),
    };
    let edit = service.edit(ADMIN_ID, DESTINATION, "10", edit).await;
    let edit = edit.unwrap();
    let baseline = edit.writes[0].document.locks[0].baseline.as_ref();
    assert_eq!(baseline.unwrap().value, Some(ItemValue::Count(5)));
    harness.record(SOURCE, &item("10", 6)).await;
    let result = harness.deliver(&edit).await;
    assert_eq!(result.writes[0].status, WriteStatus::Blocked);
    assert!(harness.gateway.batches().is_empty());
}
