use trakkin::models::{catalog::Extent, mappings::SaveMapping};

use super::*;

#[tokio::test]
async fn queuing_repair_does_not_hide_a_failed_scan() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let store = &service.catalog.store;
    let saved = harness.save(policy(true)).await;
    let scan = store.queue(OWNER_ID, SOURCE).await.unwrap();
    store.claim().await.unwrap().unwrap();
    store.fail(scan.id, "fixture interrupted").await.unwrap();
    let repair = store.queue(OWNER_ID, SOURCE).await.unwrap();
    assert!(repair.last_complete_at.is_some());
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
    support::seed_source(&pool, second).await;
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
            if approved { 2 } else { 4 }
        );
        if approved {
            assert_eq!(
                after
                    .writes
                    .iter()
                    .filter(|w| w.status == WriteStatus::Applied)
                    .count(),
                1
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
            usize::from(approved)
        );
        harness.database.shutdown().await.unwrap();
    }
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
        "profile", "state", "extent", "account", "excluded", "mapping", "planner",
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
                        .bind(support::account_id(SOURCE))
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
