use super::*;

#[tokio::test]
async fn reclaims_planning_but_fences_a_stale_lease_and_a_cancelled_plan() {
    let harness = Harness::start().await;
    let store = &harness.service.store;
    let policy = harness.save(policy(false)).await;
    let queued = harness
        .service
        .start(OWNER_ID, policy.id, true)
        .await
        .unwrap();
    assert_eq!(queued.run.status, RunStatus::Queued);
    assert!(
        harness
            .service
            .start(OWNER_ID, policy.id, false)
            .await
            .is_err()
    );
    let first = store.claim_plan().await.unwrap().unwrap();
    assert_eq!(first.id, queued.run.id);
    assert!(store.claim_plan().await.unwrap().is_none());
    sqlx::query(
        r#"
UPDATE sync_runs
SET planning_until = CURRENT_TIMESTAMP - INTERVAL '1 second'
WHERE id = $1
"#,
    )
    .bind(first.id)
    .execute(&harness.database.pool())
    .await
    .unwrap();
    let successor = store.claim_plan().await.unwrap().unwrap();
    assert_eq!(successor.id, first.id);
    store
        .finish_plan(&first, Err("Stale finding".into()))
        .await
        .unwrap();
    let current = store.run(OWNER_ID, first.id).await.unwrap();
    assert_eq!(current.run.status, RunStatus::Planning);
    assert_eq!(current.run.finding_count, 0);
    store.cancel(OWNER_ID, first.id).await.unwrap();
    store
        .finish_plan(&successor, Err("Cancelled finding".into()))
        .await
        .unwrap();
    let cancelled = store.run(OWNER_ID, successor.id).await.unwrap();
    assert_eq!(cancelled.run.status, RunStatus::Cancelled);
    assert!(
        store.policies(OWNER_ID).await.unwrap()[0]
            .active_run
            .is_none()
    );
    assert_eq!(cancelled.run.finding_count, 0);
    assert!(
        harness
            .service
            .start(OWNER_ID, policy.id, false)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_policy_with_an_impossible_timer_reports_the_expression_field() {
    let harness = Harness::start().await;
    let mut draft = policy(true);
    draft.schedule = Schedule::Cron {
        expression: "0 0 30 2 *".into(),
    };
    let error = harness
        .service
        .save_policy(OWNER_ID, None, draft)
        .await
        .unwrap_err();
    let [problem] = error.field_problems.as_slice() else {
        panic!("expected one field problem: {error}");
    };
    assert_eq!(problem.path, "schedule.expression");
    assert_eq!(problem.code, "invalid_cron");
}

#[tokio::test]
async fn a_due_trigger_materializes_once_before_a_planner_runs() {
    let harness = Harness::start().await;
    let policy = harness.save(policy(true)).await;
    sqlx::query(
        r#"
UPDATE sync_policies
SET pending_at = CURRENT_TIMESTAMP - INTERVAL '1 second'
WHERE id = $1
"#,
    )
    .bind(policy.id)
    .execute(&harness.database.pool())
    .await
    .unwrap();
    let store = &harness.service.store;
    let (one, two) = tokio::join!(store.queue_due(), store.queue_due());
    assert_ne!(one.unwrap(), two.unwrap());
    let page = store.runs(OWNER_ID, None, None, None).await.unwrap();
    let [run] = page.runs.as_slice() else {
        panic!("expected one durable scheduled run")
    };
    assert_eq!(run.status, RunStatus::Queued);
    assert_eq!(run.trigger, RunTrigger::PolicySave);
    assert!(
        store
            .policy(OWNER_ID, policy.id)
            .await
            .unwrap()
            .next_run_at
            .is_none()
    );
}

#[tokio::test]
async fn uncommitted_observation_cannot_hide_behind_an_earlier_timestamp() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let run = service
        .start(OWNER_ID, policy.id, true)
        .await
        .unwrap()
        .run
        .id;
    let pool = harness.database.pool();
    let mut writer = pool.begin().await.unwrap();
    sqlx::query(
        r#"UPDATE catalog_items
SET document = jsonb_set(document, '{state,fields,0,value,value}', '9')
WHERE source_id = $1
"#,
    )
    .bind(SOURCE)
    .execute(&mut *writer)
    .await
    .unwrap();
    assert_eq!(
        sqlx::query(
            r#"UPDATE catalog_source_updates
SET revision = revision + 1
WHERE source_id = $1
"#
        )
        .bind(SOURCE)
        .execute(&mut *writer)
        .await
        .unwrap()
        .rows_affected(),
        1
    );
    assert!(service.plan_next().await.unwrap());
    let preview = service.store.run(OWNER_ID, run).await.unwrap();
    assert!(!preview.writes.is_empty());
    assert!(
        preview
            .writes
            .iter()
            .all(|write| write.document.fields[0].value != Some(ItemValue::Count(9)))
    );
    writer.commit().await.unwrap();
    let token = preview.run.review_token;
    service
        .store
        .review(OWNER_ID, run, token, None, ReviewDecision::Approve)
        .await
        .unwrap();
    while service.execute_next().await.unwrap() {}
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn unavailable_input_does_not_authorize_an_automatic_plan() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let progress = harness.save(policy(true)).await;
    *harness.gateway.unavailable.lock().unwrap() = true;
    let descriptions = || {
        harness
            .gateway
            .descriptions
            .load(std::sync::atomic::Ordering::Relaxed)
    };
    let before = descriptions();
    let offline = service
        .preview_request(OWNER_ID, &progress.draft.request)
        .await
        .unwrap();
    assert_eq!(offline.writes.len(), 4);
    assert_eq!(before, descriptions());
    assert!(harness.gateway.lookups.lock().unwrap().is_empty());
    assert!(
        service
            .save_policy(
                OWNER_ID,
                Some((progress.id, progress.revision)),
                policy(true)
            )
            .await
            .is_err()
    );
    let run_id = harness.plan(&progress, false).await;
    assert!(!service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run_id).await.unwrap();
    assert!(result.writes.is_empty());
    assert!(result.run.finding_count > 0);
}

#[tokio::test]
async fn offline_work_is_retried_and_a_verified_noop_closes_only_its_generation() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(true)).await;
    let pool = harness.database.pool();
    let pending = || {
        sqlx::query_scalar::<_, bool>(
            "SELECT verified < requested FROM sync_policy_sources
WHERE policy_id = $1 AND source_id = $2",
        )
        .bind(policy.id)
        .bind(DESTINATION)
        .fetch_one(&pool)
    };
    *harness.gateway.unavailable.lock().unwrap() = true;
    service.start(OWNER_ID, policy.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert!(pending().await.unwrap());
    sqlx::query("UPDATE sync_policy_sources SET retry_at = current_timestamp")
        .execute(&pool)
        .await
        .unwrap();
    let catalog = &service.catalog.store;
    catalog.queue(OWNER_ID, SOURCE).await.unwrap();
    assert!(!service.store.queue_due().await.unwrap());
    assert!(catalog.claim().await.unwrap().is_some());
    assert!(!service.store.queue_due().await.unwrap());
    catalog.recover().await.unwrap();
    assert!(service.store.queue_due().await.unwrap());
    assert!(service.plan_next().await.unwrap());
    let backed_off: bool = sqlx::query_scalar(
        "SELECT retry_at > current_timestamp + interval '9 minutes'
FROM sync_policy_sources WHERE policy_id = $1 AND source_id = $2",
    )
    .bind(policy.id)
    .bind(DESTINATION)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(backed_off);
    *harness.gateway.unavailable.lock().unwrap() = false;
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .extend(["10", "20", "30", "40"].map(|k| (k.into(), 5)));
    harness.scan().await;
    sqlx::query("UPDATE sync_policy_sources SET retry_at = current_timestamp")
        .execute(&pool)
        .await
        .unwrap();
    assert!(service.store.queue_due().await.unwrap());
    assert!(pending().await.unwrap());
    assert!(service.plan_next().await.unwrap());
    assert!(!pending().await.unwrap());
    assert!(!service.execute_next().await.unwrap());
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_requested_run_looks_at_the_sources_first() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let pool = harness.database.pool();
    sqlx::query("UPDATE catalog_scans SET finished_at = current_timestamp - interval '1 hour'")
        .execute(&pool)
        .await
        .unwrap();
    service.start(OWNER_ID, policy.id, true).await.unwrap();
    assert!(!service.plan_next().await.unwrap());
    let scanned: Vec<Uuid> =
        sqlx::query_scalar("SELECT source_id FROM catalog_scans WHERE status = 'queued'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(scanned, [SOURCE]);
    assert!(service.catalog.scan_next().await.unwrap());
    assert!(service.plan_next().await.unwrap());
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn an_unmatched_item_is_checked_daily_without_filling_the_history() {
    let harness = Harness::start().await;
    let service = &harness.service;
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .extend(["10", "20", "30", "40"].map(|key| (key.into(), 5)));
    harness.scan().await;
    let source = service.catalog.store.target(SOURCE).await.unwrap();
    service
        .catalog
        .store
        .record(&source, &item("unmatched", 5))
        .await
        .unwrap();
    let policy = harness.save(policy(true)).await;
    let pool = harness.database.pool();
    for _ in 0..3 {
        sqlx::query("UPDATE sync_policies SET pending_at = current_timestamp")
            .execute(&pool)
            .await
            .unwrap();
        assert!(service.store.queue_due().await.unwrap());
        assert!(service.plan_next().await.unwrap());
        assert!(!service.store.queue_due().await.unwrap());
    }
    let page = service
        .store
        .runs(OWNER_ID, Some(policy.id), None, None)
        .await
        .unwrap();
    assert_eq!(page.runs.len(), 1);
    assert_eq!(page.runs[0].status, RunStatus::Completed);
    assert_eq!(page.runs[0].finding_count, 1);
    let (daily, entries): (bool, i64) = sqlx::query_as(
        "SELECT
    retry_at > current_timestamp + interval '23 hours' AS daily,
    (SELECT count(*) FROM activity WHERE kind = 'run') AS entries
FROM sync_policy_sources WHERE policy_id = $1 AND source_id = $2",
    )
    .bind(policy.id)
    .bind(DESTINATION)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(daily);
    assert_eq!(entries, 1);
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn deselection_pauses_routes_and_keeps_possible_dispatches() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(true)).await;
    let run = service
        .start(OWNER_ID, policy.id, false)
        .await
        .unwrap()
        .run
        .id;
    service.plan_next().await.unwrap();
    let delivery = service.store.claim_delivery().await.unwrap().unwrap();
    let write = service
        .store
        .claim_writes(&delivery, 1)
        .await
        .unwrap()
        .pop()
        .unwrap();
    service
        .store
        .mark_dispatched(&delivery, &[write.id], &[])
        .await
        .unwrap();
    let repo = PostgresConnectionRepository::new(
        harness.database.pool(),
        ConnectionMasterKey::new([7; 32]),
    );
    use trakkin::services::connections::SourceSelection;
    let connection = catalog::connection_id(DESTINATION);
    assert!(
        repo.select_connection_sources(connection, SourceSelection::default())
            .await
            .is_err()
    );
    repo.select_connection_sources(
        connection,
        SourceSelection {
            confirm_synchronization_impact: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert!(
        !service
            .store
            .policy(OWNER_ID, policy.id)
            .await
            .unwrap()
            .draft
            .enabled
    );
    let result = service.store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(result.writes.len(), 4);
    for stored in result.writes {
        assert_eq!(
            stored.status,
            if stored.id == write.id {
                WriteStatus::Uncertain
            } else {
                WriteStatus::Blocked
            }
        );
    }
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn drift_before_preview_cannot_bypass_an_existing_status_writer() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let progress = harness.save(policy(true)).await;
    let mut status = policy(true);
    status.name = "Protect independent status writer".into();
    status.request.selections = vec![Selected {
        data: Selection::Status,
        resolver: Resolver::Precedence,
    }];
    service.save_policy(OWNER_ID, None, status).await.unwrap();
    *harness.gateway.drift.lock().unwrap() = true;
    let run_id = harness.plan(&progress, false).await;
    assert!(!service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run_id).await.unwrap();
    assert_eq!(result.impact.pending, 4);
    assert_eq!(result.impact.status_changes, 4);
    assert!(
        service
            .store
            .review(
                OWNER_ID,
                run_id,
                result.run.review_token,
                None,
                ReviewDecision::Approve
            )
            .await
            .is_err()
    );
    let blocked = service.store.run(OWNER_ID, run_id).await.unwrap();
    assert_eq!(blocked.writes.len(), 4);
    assert!(
        blocked
            .writes
            .iter()
            .all(|write| write.status == WriteStatus::Cancelled && write.attempts == 0)
    );
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}
