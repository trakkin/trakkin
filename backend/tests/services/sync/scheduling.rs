use sqlx::AssertSqlSafe;
use trakkin::{
    services::connections::SourceSelection,
    storage::connections::{ConnectionMasterKey, PostgresConnectionRepository},
};

use super::*;

const KEYS: [&str; 4] = ["10", "20", "30", "40"];

#[tokio::test]
async fn an_expired_or_cancelled_planner_cannot_finish_a_run() {
    let harness = Harness::start().await;
    let service = &harness.service;
    let store = &service.store;
    let policy = harness.save(policy(false)).await;
    let queued = service.start(OWNER_ID, policy.id, true).await.unwrap();
    assert_eq!(queued.run.status, RunStatus::Queued);
    assert!(service.start(OWNER_ID, policy.id, false).await.is_err());
    let first = store.claim_plan().await.unwrap().unwrap();
    assert_eq!(first.id, queued.run.id);
    assert!(store.claim_plan().await.unwrap().is_none());
    harness
        .execute("UPDATE sync_runs SET planning_until = current_timestamp - INTERVAL '1 second'")
        .await;
    let successor = store.claim_plan().await.unwrap().unwrap();
    assert_eq!(successor.id, first.id);
    let fail = |claim| store.finish_plan(claim, Err("Too late".into()));
    fail(&first).await.unwrap();
    let current = harness.run(first.id).await;
    assert_eq!(current.run.status, RunStatus::Planning);
    assert_eq!(current.run.finding_count, 0);
    store.cancel(OWNER_ID, first.id).await.unwrap();
    fail(&successor).await.unwrap();
    let cancelled = harness.run(successor.id).await;
    assert_eq!(cancelled.run.status, RunStatus::Cancelled);
    assert_eq!(cancelled.run.finding_count, 0);
    let policies = store.policies(OWNER_ID).await.unwrap();
    assert!(policies[0].active_run.is_none());
    service.start(OWNER_ID, policy.id, false).await.unwrap();
}

#[tokio::test]
async fn a_due_policy_is_queued_once_by_two_schedulers() {
    let harness = Harness::start().await;
    let policy = harness.save(policy(true)).await;
    harness
        .execute("UPDATE sync_policies SET pending_at = current_timestamp - INTERVAL '1 second'")
        .await;
    let store = &harness.service.store;
    let (one, two) = tokio::join!(store.queue_due(), store.queue_due());
    assert_ne!(one.unwrap(), two.unwrap());
    let page = store.runs(OWNER_ID, None, None, None).await.unwrap();
    let [run] = page.runs.as_slice() else {
        panic!("expected one scheduled run")
    };
    assert_eq!(run.status, RunStatus::Queued);
    assert_eq!(run.trigger, RunTrigger::PolicySave);
    let policy = store.policy(OWNER_ID, policy.id).await.unwrap();
    assert!(policy.next_run_at.is_none());
}

#[tokio::test]
async fn an_observation_committed_after_the_plan_revokes_it() {
    let harness = Harness::scanned().await;
    let policy = harness.save(policy(false)).await;
    let mut writer = harness.database.pool.begin().await.unwrap();
    for statement in [
        r#"
UPDATE catalog_items
SET document = jsonb_set(document, '{state,fields,0,value,value}', '9')
WHERE source_id = $1
"#,
        "UPDATE catalog_source_updates SET revision = revision + 1 WHERE source_id = $1",
    ] {
        let updated = sqlx::query(statement).bind(SOURCE).execute(&mut *writer);
        assert!(updated.await.unwrap().rows_affected() > 0);
    }
    let preview = harness.plan(&policy, true).await;
    assert_eq!(preview.writes.len(), 4);
    for write in &preview.writes {
        assert_eq!(write.document.fields[0].value, Some(ItemValue::Count(5)));
    }
    writer.commit().await.unwrap();
    harness.approve(&preview).await.unwrap();
    harness.deliver(&preview).await;
    assert!(harness.gateway.batches().is_empty());
}

#[tokio::test]
async fn an_offline_source_allows_a_preview_but_no_run_until_it_is_back() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let saved = harness.save(policy(true)).await;
    let pool = &harness.database.pool;
    let target = async |column: &'static str| {
        let statement = format!(
            "SELECT {column} FROM sync_policy_sources WHERE policy_id = $1 AND source_id = $2"
        );
        sqlx::query_scalar::<_, bool>(AssertSqlSafe(statement))
            .bind(saved.id)
            .bind(DESTINATION)
            .fetch_one(pool)
            .await
            .unwrap()
    };
    let retry_now = "UPDATE sync_policy_sources SET retry_at = current_timestamp";
    *harness.gateway.unavailable.lock().unwrap() = true;
    let descriptions = harness.gateway.descriptions();
    let request = &saved.draft.request;
    let preview = service.preview_request(OWNER_ID, request).await.unwrap();
    assert_eq!(preview.writes.len(), 4);
    assert_eq!(harness.gateway.descriptions(), descriptions);
    assert!(harness.gateway.lookups.lock().unwrap().is_empty());
    let current = Some((saved.id, saved.revision));
    let changed = service.save_policy(OWNER_ID, current, policy(true)).await;
    assert!(changed.is_err());

    let run = harness.plan(&saved, false).await;
    assert!(run.writes.is_empty());
    assert!(run.run.finding_count > 0);
    assert!(target("verified < requested").await);
    harness.execute(retry_now).await;
    let catalog = &service.catalog.store;
    catalog.queue(OWNER_ID, SOURCE).await.unwrap();
    assert!(!service.store.queue_due().await.unwrap());
    assert!(catalog.claim().await.unwrap().is_some());
    assert!(!service.store.queue_due().await.unwrap());
    catalog.recover().await.unwrap();
    assert!(service.store.queue_due().await.unwrap());
    assert!(service.plan_next().await.unwrap());
    assert!(target("retry_at > current_timestamp + INTERVAL '9 minutes'").await);

    *harness.gateway.unavailable.lock().unwrap() = false;
    harness.gateway.set_progress(KEYS, 5);
    harness.scan().await;
    harness.execute(retry_now).await;
    assert!(service.store.queue_due().await.unwrap());
    assert!(target("verified < requested").await);
    assert!(service.plan_next().await.unwrap());
    assert!(target("verified = requested").await);
    assert!(!service.execute_next().await.unwrap());
}

#[tokio::test]
async fn a_requested_run_looks_at_the_sources_first() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    harness
        .execute("UPDATE catalog_scans SET finished_at = current_timestamp - INTERVAL '1 hour'")
        .await;
    service.start(OWNER_ID, policy.id, true).await.unwrap();
    assert!(!service.plan_next().await.unwrap());
    let scanned = sqlx::query_scalar::<_, Uuid>(
        "SELECT source_id FROM catalog_scans WHERE status = 'queued'",
    )
    .fetch_all(&harness.database.pool)
    .await
    .unwrap();
    assert_eq!(scanned, [SOURCE]);
    assert!(service.catalog.scan_next().await.unwrap());
    assert!(service.plan_next().await.unwrap());
}

#[tokio::test]
async fn an_unmatched_item_is_checked_daily_without_filling_the_history() {
    let harness = Harness::start().await;
    let store = &harness.service.store;
    harness.gateway.set_progress(KEYS, 5);
    harness.scan().await;
    harness.record(SOURCE, &item("unmatched", 5)).await;
    let policy = harness.save(policy(true)).await;
    for _ in 0..3 {
        harness
            .execute("UPDATE sync_policies SET pending_at = current_timestamp")
            .await;
        assert!(store.queue_due().await.unwrap());
        assert!(harness.service.plan_next().await.unwrap());
        assert!(!store.queue_due().await.unwrap());
    }
    let page = store.runs(OWNER_ID, Some(policy.id), None, None).await;
    let runs = page.unwrap().runs;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].status, RunStatus::Completed);
    assert_eq!(runs[0].finding_count, 1);
    let (daily, entries) = sqlx::query_as::<_, (bool, i64)>(
        r#"
SELECT
    retry_at > current_timestamp + INTERVAL '23 hours' AS daily,
    (SELECT count(*) FROM activity WHERE kind = 'run') AS entries
FROM sync_policy_sources WHERE policy_id = $1 AND source_id = $2
"#,
    )
    .bind(policy.id)
    .bind(DESTINATION)
    .fetch_one(&harness.database.pool)
    .await
    .unwrap();
    assert!(daily);
    assert_eq!(entries, 1);
}

#[tokio::test]
async fn excluding_a_library_pauses_its_policies_and_keeps_changes_that_may_have_been_sent() {
    let harness = Harness::scanned().await;
    let store = &harness.service.store;
    let policy = harness.save(policy(true)).await;
    let run = harness.plan(&policy, false).await;
    let lease = store.claim_delivery().await.unwrap().unwrap();
    let sent = store.claim_writes(&lease, 1).await.unwrap().remove(0);
    let dispatched = store.mark_dispatched(&lease, &[sent.id], &[]).await;
    dispatched.unwrap();
    let pool = harness.database.pool.clone();
    let connections = PostgresConnectionRepository::new(pool, ConnectionMasterKey::new([7; 32]));
    let connection = catalog::connection_id(DESTINATION);
    for confirmed in [false, true] {
        let none = SourceSelection {
            confirm_synchronization_impact: confirmed,
            ..Default::default()
        };
        let saved = connections
            .select_connection_sources(connection, none)
            .await;
        assert_eq!(saved.is_ok(), confirmed);
    }
    let policy = store.policy(OWNER_ID, policy.id).await.unwrap();
    assert!(!policy.draft.enabled);
    let result = harness.run(run.run.id).await;
    assert_eq!(result.writes.len(), 4);
    for write in result.writes {
        let status = if write.id == sent.id {
            WriteStatus::Uncertain
        } else {
            WriteStatus::Blocked
        };
        assert_eq!(write.status, status);
    }
}
