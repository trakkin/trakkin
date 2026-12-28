use trakkin::{
    models::catalog::Extent, models::mappings::SaveMapping, services::sync::Edit,
    storage::sync::LockMode,
};

use super::*;

#[tokio::test]
async fn queuing_repair_does_not_hide_a_failed_scan() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let store = &service.catalog.store;
    let saved = harness.save(policy(true)).await;
    let scan = store.queue(OWNER_ID, SOURCE).await.unwrap();
    store.claim().await.unwrap().unwrap();
    store
        .fail(
            scan.id,
            &trakkin::error::ApplicationError::internal("fixture interrupted"),
        )
        .await
        .unwrap();
    let repair = store.queue(OWNER_ID, SOURCE).await.unwrap();
    assert!(repair.last_complete_at.is_some());
    let attention = ActivityStore::new(harness.database.pool())
        .page(OWNER_ID, TimelineFilter::Attention, None, None, None)
        .await
        .unwrap();
    assert!(
        attention
            .events
            .iter()
            .any(|event| event.source_id == Some(SOURCE)
                && event.summary.as_deref() == Some("fixture interrupted"))
    );
    let run = service.start(OWNER_ID, saved.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert_eq!(
        service
            .store
            .run(OWNER_ID, run.run.id)
            .await
            .unwrap()
            .run
            .status,
        RunStatus::Failed
    );
    assert!(!service.execute_next().await.unwrap());
    assert!(service.catalog.scan_next().await.unwrap());
    let run = service.start(OWNER_ID, saved.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert_eq!(
        service
            .store
            .run(OWNER_ID, run.run.id)
            .await
            .unwrap()
            .run
            .status,
        RunStatus::Applying
    );
}

#[tokio::test]
async fn scheduling_observes_two_sources_committing_in_reverse_order() {
    let harness = Harness::start().await;
    let pool = harness.database.pool();
    let service = &harness.service;
    let second = Uuid::from_u128(23);
    catalog::seed_source(&pool, second).await;
    let mut draft = policy(true);
    draft.request.sources.push(second);
    let saved = harness.save(draft).await;
    service.store.schedule_source_changes().await.unwrap();
    let clear = || {
        sqlx::query("UPDATE sync_policies SET pending_at = NULL, pending_trigger = NULL")
            .execute(&pool)
    };
    clear().await.unwrap();
    let mut earlier = pool.begin().await.unwrap();
    sqlx::query("UPDATE catalog_source_updates SET revision = revision + 1 WHERE source_id = $1")
        .bind(SOURCE)
        .execute(&mut *earlier)
        .await
        .unwrap();
    let target = service.catalog.store.target(second).await.unwrap();
    service
        .catalog
        .store
        .record(&target, &item("20", 3))
        .await
        .unwrap();
    let pending = || service.store.policy(OWNER_ID, saved.id);
    service.store.schedule_source_changes().await.unwrap();
    assert!(pending().await.unwrap().next_run_at.is_some());
    clear().await.unwrap();
    service.store.schedule_source_changes().await.unwrap();
    assert!(pending().await.unwrap().next_run_at.is_none());
    earlier.commit().await.unwrap();
    service.store.schedule_source_changes().await.unwrap();
    assert!(pending().await.unwrap().next_run_at.is_some());
}

#[tokio::test]
async fn stale_run_supersedes_only_unsent_work_and_replans_once_for_review() {
    for approved in [false, true] {
        let harness = Harness::scanned().await;
        let service = &harness.service;
        let pool = harness.database.pool();
        let saved = harness.save(policy(true)).await;
        sqlx::query("UPDATE sync_policies SET pending_at = NULL, pending_trigger = NULL")
            .execute(&pool)
            .await
            .unwrap();
        let run = harness.plan(&saved, true).await;
        let preview = service.store.run(OWNER_ID, run).await.unwrap();
        if approved {
            service
                .store
                .review(
                    OWNER_ID,
                    run,
                    preview.run.review_token,
                    None,
                    ReviewDecision::Approve,
                )
                .await
                .unwrap();
            assert!(service.execute_next().await.unwrap());
        }
        let changed = if approved {
            service
                .store
                .run(OWNER_ID, run)
                .await
                .unwrap()
                .writes
                .into_iter()
                .find(|w| w.status == WriteStatus::Queued)
                .unwrap()
                .document
                .item_key
        } else {
            "10".into()
        };
        let source = service.catalog.store.target(SOURCE).await.unwrap();
        service
            .catalog
            .store
            .record(&source, &item(&changed, 7))
            .await
            .unwrap();
        if approved {
            assert!(service.execute_next().await.unwrap());
        } else {
            assert!(
                service
                    .store
                    .review(
                        OWNER_ID,
                        run,
                        preview.run.review_token,
                        None,
                        ReviewDecision::Approve
                    )
                    .await
                    .is_err()
            );
        }
        let after = service.store.run(OWNER_ID, run).await.unwrap();
        assert_eq!(after.run.status, RunStatus::Failed);
        assert_eq!(
            after
                .writes
                .iter()
                .filter(|w| w.status == WriteStatus::Blocked)
                .count(),
            if approved { 1 } else { 4 }
        );
        if approved {
            assert_eq!(
                after
                    .writes
                    .iter()
                    .filter(|w| w.status == WriteStatus::Applied)
                    .count(),
                2
            );
            assert_eq!(
                after
                    .writes
                    .iter()
                    .filter(|w| w.status == WriteStatus::Uncertain)
                    .count(),
                1
            );
        }
        assert!(
            service
                .store
                .policy(OWNER_ID, saved.id)
                .await
                .unwrap()
                .next_run_at
                .is_some()
        );
        assert!(!service.store.queue_due().await.unwrap());
        for n in 8..12 {
            service
                .catalog
                .store
                .record(&source, &item(&changed, n))
                .await
                .unwrap();
            service.store.schedule_source_changes().await.unwrap();
        }
        sqlx::query("UPDATE sync_policies SET pending_at = current_timestamp")
            .execute(&pool)
            .await
            .unwrap();
        assert!(service.store.queue_due().await.unwrap());
        assert!(!service.store.queue_due().await.unwrap());
        assert!(service.plan_next().await.unwrap());
        assert!(!service.execute_next().await.unwrap());
        let runs = service
            .store
            .runs(
                OWNER_ID,
                Some(saved.id),
                Some(RunStatus::AwaitingReview),
                None,
            )
            .await
            .unwrap()
            .runs;
        assert_eq!(runs.len(), 1);
        let new = service.store.run(OWNER_ID, runs[0].id).await.unwrap();
        assert!(new.writes.iter().any(|w| w.document.item_key == changed
            && w.document.fields[0].value == Some(ItemValue::Count(11))));
        service.store.cancel(OWNER_ID, new.run.id).await.unwrap();
        assert!(
            service
                .store
                .review(
                    OWNER_ID,
                    new.run.id,
                    new.run.review_token,
                    None,
                    ReviewDecision::Approve
                )
                .await
                .is_err()
        );
        assert!(
            service
                .store
                .policy(OWNER_ID, saved.id)
                .await
                .unwrap()
                .next_run_at
                .is_none()
        );
        assert_eq!(
            harness.gateway.received_batches.lock().unwrap().len(),
            2 * usize::from(approved)
        );
        harness.database.shutdown().await.unwrap();
    }
}

async fn matching_catalogs() -> Harness {
    let harness = Harness::start().await;
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .extend(["10", "20", "30", "40"].map(|key| (key.into(), 5)));
    harness.scan().await;
    harness
}

async fn plan_due(harness: &Harness) -> trakkin::storage::sync::RunDetail {
    let service = &harness.service;
    service.store.schedule_source_changes().await.unwrap();
    let updated =
        sqlx::query("UPDATE sync_policies SET pending_at = now() WHERE pending_at IS NOT NULL")
            .execute(&harness.database.pool())
            .await
            .unwrap();
    assert_eq!(updated.rows_affected(), 1);
    assert!(service.store.queue_due().await.unwrap());
    let run = service
        .store
        .runs(OWNER_ID, None, None, None)
        .await
        .unwrap()
        .runs[0]
        .id;
    assert!(service.plan_next().await.unwrap());
    service.store.run(OWNER_ID, run).await.unwrap()
}

#[tokio::test]
async fn source_changes_replan_only_affected_groups_after_a_verified_baseline() {
    let harness = matching_catalogs().await;
    let service = &harness.service;
    let saved = harness.save(policy(true)).await;
    let source = service.catalog.store.target(SOURCE).await.unwrap();
    let destination = service.catalog.store.target(DESTINATION).await.unwrap();
    let run_due = || plan_due(&harness);
    let initial = run_due().await;
    let coverage = initial.coverage.unwrap();
    assert_eq!(coverage.items, 8);
    assert!(!coverage.incremental);
    assert_eq!(initial.run.status, RunStatus::Completed);
    let mut changed = item("10", 5);
    changed.state.as_mut().unwrap().fields[0].changed_at = Some(12);
    service
        .catalog
        .store
        .record(&source, &changed)
        .await
        .unwrap();
    let delta = run_due().await;
    assert_eq!(delta.run.trigger, RunTrigger::SourceChange);
    let coverage = delta.coverage.unwrap();
    assert_eq!(coverage.items, 2);
    assert!(coverage.incremental);
    assert!(delta.writes.is_empty());

    let mut structural = item("30", 5);
    structural.extents.push(Extent {
        axis: "episode".into(),
        count: 10,
        complete: true,
    });
    service
        .catalog
        .store
        .record(&source, &structural)
        .await
        .unwrap();
    let coverage = run_due().await.coverage.unwrap();
    assert_eq!(coverage.items, 8);
    assert!(!coverage.incremental);

    service
        .catalog
        .store
        .record(&destination, &item("20", 0))
        .await
        .unwrap();
    service
        .catalog
        .store
        .record(&source, &item("10", 7))
        .await
        .unwrap();
    let delta = run_due().await;
    let coverage = delta.coverage.unwrap();
    assert!(coverage.incremental);
    assert_eq!(coverage.items, 4);
    let full = service
        .preview_request(OWNER_ID, &saved.draft.request)
        .await
        .unwrap();
    assert_eq!(delta.writes.len(), 2);
    assert_eq!(delta.writes.len(), full.writes.len());
    for row in delta.writes {
        let expected = full
            .writes
            .iter()
            .find(|w| w.item_key == row.document.item_key)
            .unwrap();
        assert_eq!(row.document.fields, expected.fields);
        assert_eq!(row.document.contributors, expected.contributors);
    }
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn released_locks_do_not_hide_changes_from_the_next_source_run() {
    let harness = matching_catalogs().await;
    let service = &harness.service;
    service
        .put_lock(OWNER_ID, DESTINATION, "10", LockMode::Permanent, progress())
        .await
        .unwrap();
    let source = service.catalog.store.target(SOURCE).await.unwrap();
    service
        .catalog
        .store
        .record(&source, &item("10", 7))
        .await
        .unwrap();
    harness.save(policy(true)).await;
    let locked = plan_due(&harness).await;
    assert_eq!(locked.run.status, RunStatus::Completed);
    assert!(locked.writes.is_empty());
    service
        .store
        .unlock(DESTINATION, "10", &progress())
        .await
        .unwrap();
    service
        .catalog
        .store
        .record(&source, &item("20", 6))
        .await
        .unwrap();
    let unlocked = plan_due(&harness).await;
    assert_eq!(unlocked.run.trigger, RunTrigger::SourceChange);
    assert!(!unlocked.coverage.unwrap().incremental);
    let keys = unlocked
        .writes
        .iter()
        .map(|w| w.document.item_key.as_str())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(keys, ["10", "20"].into());
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_new_competing_match_only_revokes_its_decision() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let saved = harness.save(policy(true)).await;
    let run = harness.plan(&saved, false).await;
    let (has_candidates, fingerprints): (bool, i64) = sqlx::query_as(
        r#"
SELECT
    content_evidence ? 'candidates' AS has_candidates,
    (
        SELECT count(*) FROM sync_writes
        WHERE run_id = $1 AND octet_length(candidate_digest) = 32
    ) AS fingerprints
FROM sync_runs WHERE id = $1
"#,
    )
    .bind(run)
    .fetch_one(&harness.database.pool())
    .await
    .unwrap();
    assert!(!has_candidates);
    assert_eq!(fingerprints, 4);
    let mut competitor = item("10", 5);
    competitor.key = "new".into();
    let target = service.catalog.store.target(DESTINATION).await.unwrap();
    service
        .catalog
        .store
        .record(&target, &competitor)
        .await
        .unwrap();
    while service.execute_next().await.unwrap() {}
    let result = service.store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(result.writes.len(), 4);
    for write in result.writes {
        assert_eq!(write.attempts, i32::from(write.document.item_key != "10"));
    }
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn skipping_and_locking_captures_the_observed_value_and_proposed_baseline() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let saved = harness.save(policy(true)).await;
    let run = harness.plan(&saved, true).await;
    let detail = service.store.run(OWNER_ID, run).await.unwrap();
    let write = &detail.writes[0];
    let decision = ReviewDecision::SkipAndLock {
        mode: LockMode::UntilSourcesChange,
    };
    let result = service
        .store
        .review(
            OWNER_ID,
            run,
            detail.run.review_token,
            Some(&[write.id]),
            decision,
        )
        .await
        .unwrap();
    assert!(
        result
            .writes
            .iter()
            .any(|row| row.id == write.id && row.status == WriteStatus::Skipped)
    );
    let locks = service
        .store
        .locks(DESTINATION, &write.document.item_key)
        .await
        .unwrap();
    assert_eq!(locks.len(), 1);
    assert!(matches!(locks[0].mode, LockMode::UntilSourcesChange));
    assert_eq!(locks[0].value.value, write.document.before[0].value);
    assert_eq!(locks[0].baseline.as_ref(), write.document.fields.first());
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn approving_a_batch_requires_every_destination_item_to_still_exist() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let saved = harness.save(policy(true)).await;
    let run = harness.plan(&saved, true).await;
    let before = service.store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(before.writes.len(), 4);
    let missing = &before.writes[0].document.item_key;
    let deleted = sqlx::query("DELETE FROM catalog_items WHERE source_id = $1 AND item_key = $2")
        .bind(DESTINATION)
        .bind(missing)
        .execute(&harness.database.pool())
        .await
        .unwrap();
    assert_eq!(deleted.rows_affected(), 1);
    assert!(
        service
            .store
            .review(
                OWNER_ID,
                run,
                before.run.review_token,
                None,
                ReviewDecision::Approve
            )
            .await
            .is_err()
    );
    let after = service.store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(after.writes.len(), before.writes.len());
    assert!(
        after
            .writes
            .iter()
            .all(|write| write.status == WriteStatus::Review)
    );
    service
        .store
        .review(
            OWNER_ID,
            run,
            before.run.review_token,
            Some(&[before.writes[1].id]),
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn stale_observations_block_review_and_dispatch() {
    for change in [
        "profile", "state", "extent", "account", "excluded", "mapping", "lock", "planner",
    ] {
        for approve_first in [false, true] {
            let harness = Harness::scanned().await;
            let service = &harness.service;
            let saved = harness.save(policy(true)).await;
            let run = harness.plan(&saved, true).await;
            let detail = service.store.run(OWNER_ID, run).await.unwrap();
            let write = detail
                .writes
                .iter()
                .find(|w| w.document.item_key == "10")
                .unwrap();
            let selected = [write.id];
            let approve = || {
                service.store.review(
                    OWNER_ID,
                    run,
                    detail.run.review_token,
                    Some(&selected),
                    ReviewDecision::Approve,
                )
            };
            if approve_first {
                approve().await.unwrap();
            }
            let pool = harness.database.pool();
            match change {
                "profile" => {
                    *harness.gateway.drift.lock().unwrap() = true;
                    service
                        .catalog
                        .store
                        .queue(OWNER_ID, DESTINATION)
                        .await
                        .unwrap();
                    service.catalog.scan_next().await.unwrap();
                }
                "account" => {
                    sqlx::query("UPDATE accounts SET provider_key_value = 'another' WHERE id = $1")
                        .bind(catalog::account_id(SOURCE))
                        .execute(&pool)
                        .await
                        .unwrap();
                }
                "excluded" => {
                    sqlx::query("UPDATE sources SET included = FALSE WHERE id = $1")
                        .bind(SOURCE)
                        .execute(&pool)
                        .await
                        .unwrap();
                }
                "lock" => {
                    service
                        .put_lock(OWNER_ID, DESTINATION, "10", LockMode::Permanent, progress())
                        .await
                        .unwrap();
                }
                "planner" => {
                    sqlx::query(
                        r#"
UPDATE sync_runs SET
    content_evidence = jsonb_set(content_evidence, '{planner_revision}', '0')
WHERE id = $1
"#,
                    )
                    .bind(run)
                    .execute(&pool)
                    .await
                    .unwrap();
                }
                "mapping" => {
                    let mappings = &service.preview.mappings;
                    mappings
                        .save(SaveMapping {
                            expected_fingerprint: mappings.state().await.unwrap().fingerprint,
                            record: "example.tracker://media/10 <=> another.private://thing/z"
                                .into(),
                            replaces: None,
                        })
                        .await
                        .unwrap();
                }
                "extent" | "state" => {
                    let target = service.catalog.target(OWNER_ID, DESTINATION).await.unwrap();
                    let mut updated = item("10", if change == "state" { 3 } else { 0 });
                    if change == "extent" {
                        updated.extents.push(Extent {
                            axis: "episode".into(),
                            count: 7,
                            complete: false,
                        });
                    }
                    service
                        .catalog
                        .store
                        .record(&target, &updated)
                        .await
                        .unwrap();
                }
                _ => unreachable!(),
            }
            if approve_first {
                assert!(service.execute_next().await.unwrap());
                let after = service.store.run(OWNER_ID, run).await.unwrap();
                let changed = after.writes.iter().find(|w| w.id == write.id).unwrap();
                assert_eq!(changed.attempts, 0, "{change}: {changed:?}");
                assert!(
                    matches!(changed.status, WriteStatus::Review | WriteStatus::Blocked),
                    "{change}: {changed:?}"
                );
            } else {
                assert!(approve().await.is_err(), "stale {change} was accepted");
            }
            assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
            harness.database.shutdown().await.unwrap();
        }
    }
}

#[tokio::test]
async fn an_undeclared_source_field_cannot_supply_a_temporary_baseline() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    harness.save(policy(true)).await;
    sqlx::query(
        r#"
UPDATE catalog_source_updates
SET
    profile
    = jsonb_set(profile, '{capabilityProfiles,0,fields}', '[]'),
    revision = revision + 1
WHERE source_id = $1
"#,
    )
    .bind(SOURCE)
    .execute(&harness.database.pool())
    .await
    .unwrap();
    let before = harness
        .gateway
        .descriptions
        .load(std::sync::atomic::Ordering::Relaxed);
    let result = service
        .put_lock(
            OWNER_ID,
            DESTINATION,
            "10",
            LockMode::UntilSourcesChange,
            progress(),
        )
        .await;
    assert!(result.is_err(), "suppressed progress produced a baseline");
    assert_eq!(
        before,
        harness
            .gateway
            .descriptions
            .load(std::sync::atomic::Ordering::Relaxed)
    );
}

#[tokio::test]
async fn a_progress_advance_observed_before_dispatch_revokes_derived_status() {
    let harness = Harness::start().await;
    harness.scan().await;
    let service = &harness.service;
    let mut draft = policy(true);
    draft.request.rules.derive_status = true;
    let policy = harness.save(draft).await;
    let run = harness.plan(&policy, false).await;
    let planned = service.store.run(OWNER_ID, run).await.unwrap();
    for write in planned.writes {
        assert_eq!(write.document.fields.len(), 2);
        harness
            .gateway
            .progress
            .lock()
            .unwrap()
            .insert(write.document.item_key, 5);
    }
    while service.execute_next().await.unwrap() {}
    let result = service.store.run(OWNER_ID, run).await.unwrap();
    assert!(
        result
            .writes
            .iter()
            .all(|write| write.status == WriteStatus::Blocked),
        "obsolete status inference remained approvable"
    );
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn temporary_locks_follow_the_mapping_chain_to_the_source_counter() {
    let harness = matching_catalogs().await;
    let service = &harness.service;
    let destination = service.catalog.store.target(DESTINATION).await.unwrap();
    let mut copy = item("copy", 1);
    copy.key = "10".into();
    service
        .catalog
        .store
        .record(&destination, &copy)
        .await
        .unwrap();
    let mappings = &service.preview.mappings;
    mappings.save(SaveMapping {
        expected_fingerprint: mappings.state().await.unwrap().fingerprint,
        record: "example.tracker://media/10 :: episode(episode=1..) <=> example.bridge://series/1 :: episode(episode=1..)\n\n\
                 example.bridge://series/1 :: episode(episode=1..) <=> example.tracker://media/copy :: episode(episode=1..)".into(),
        replaces: None,
    }).await.unwrap();
    harness.save(policy(true)).await;
    let lock = service
        .put_lock(
            OWNER_ID,
            DESTINATION,
            "10",
            LockMode::UntilSourcesChange,
            progress(),
        )
        .await
        .unwrap();
    assert_eq!(lock.baseline.unwrap().value, Some(ItemValue::Count(5)));
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn equal_source_intention_is_a_baseline_and_is_fenced_until_dispatch() {
    let harness = Harness::start().await;
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .insert("10".into(), 5);
    harness.scan().await;
    let service = &harness.service;
    let mode = LockMode::UntilSourcesChange;
    assert!(
        service
            .put_lock(OWNER_ID, DESTINATION, "10", mode, progress())
            .await
            .is_err()
    );
    harness.save(policy(true)).await;
    let lock = service
        .put_lock(OWNER_ID, DESTINATION, "10", mode, progress())
        .await
        .unwrap();
    assert_eq!(lock.baseline.unwrap().value, Some(ItemValue::Count(5)));
    let edit = service
        .edit(
            OWNER_ID,
            DESTINATION,
            "10",
            Edit {
                fields: vec![FieldValue {
                    field: progress(),
                    value: Some(ItemValue::Count(4)),
                    changed_at: None,
                }],
                lock: Some(mode),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        edit.writes[0].document.locks[0]
            .baseline
            .as_ref()
            .unwrap()
            .value,
        Some(ItemValue::Count(5))
    );
    let target = service.catalog.target(OWNER_ID, SOURCE).await.unwrap();
    service
        .catalog
        .store
        .record(&target, &item("10", 6))
        .await
        .unwrap();
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, edit.run.id).await.unwrap();
    assert_eq!(result.writes[0].status, WriteStatus::Blocked);
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}
