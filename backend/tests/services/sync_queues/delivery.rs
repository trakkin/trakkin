use super::*;

async fn recover_dispatch(reassign: bool) {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let run_id = harness.plan(&policy, false).await;
    let lease = service.store.claim_delivery().await.unwrap().unwrap();
    let writes = service.store.claim_writes(&lease, 2).await.unwrap();
    let ids: Vec<_> = writes.iter().map(|write| write.id).collect();
    let started = service
        .store
        .mark_dispatched(&lease, &ids, &[])
        .await
        .unwrap();
    assert_eq!(started.attempts.len(), 2);
    if reassign {
        let key = &writes[0].document.item_key;
        *harness.gateway.reassigned.lock().unwrap() = Some(key.clone());
        let target = service.catalog.store.target(DESTINATION).await.unwrap();
        let mut replacement = item(key, 5);
        replacement.addresses = vec![ContentAddress::reference(
            "example.tracker://media/replacement",
        )];
        service
            .catalog
            .store
            .record(&target, &replacement)
            .await
            .unwrap();
    }
    for write in &writes {
        harness
            .gateway
            .progress
            .lock()
            .unwrap()
            .insert(write.document.item_key.clone(), 5);
    }
    sqlx::query(
        r#"
UPDATE sync_deliveries SET expires_at = CURRENT_TIMESTAMP - INTERVAL '1 second'
WHERE source_id = $1
"#,
    )
    .bind(DESTINATION)
    .execute(&harness.database.pool())
    .await
    .unwrap();
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run_id).await.unwrap();
    assert_eq!(result.run.status, RunStatus::Applying);
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|write| write.status == WriteStatus::Applied)
            .count(),
        if reassign { 1 } else { 2 }
    );
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|w| w.status == WriteStatus::Uncertain)
            .count(),
        usize::from(reassign)
    );
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn delivery_batches_distinct_items_and_reads_back_a_lost_response_without_replaying() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let run_id = harness.plan(&policy, false).await;
    let source_lease = service.store.claim_delivery().await.unwrap().unwrap();
    assert!(service.store.claim_delivery().await.unwrap().is_none());
    let preflight = service.store.claim_writes(&source_lease, 2).await.unwrap();
    assert_eq!(preflight.len(), 2);
    assert!(
        preflight
            .iter()
            .all(|write| write.attempts == 0 && write.status == WriteStatus::Queued)
    );
    sqlx::query(
        r#"
UPDATE sync_deliveries SET expires_at = CURRENT_TIMESTAMP - INTERVAL '1 second'
WHERE source_id = $1
"#,
    )
    .bind(DESTINATION)
    .execute(&harness.database.pool())
    .await
    .unwrap();
    assert!(service.execute_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    assert!(!service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run_id).await.unwrap();
    assert_eq!(result.run.status, RunStatus::Failed);
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|write| write.status == WriteStatus::Applied)
            .count(),
        3
    );
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|write| write.status == WriteStatus::Uncertain)
            .count(),
        1
    );
    let batches = harness.gateway.received_batches.lock().unwrap().clone();
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
    let mut lost = batches[0].clone();
    lost.sort();
    assert!(
        harness
            .gateway
            .reads
            .lock()
            .unwrap()
            .windows(2)
            .any(|last| last == [lost.clone(), lost.clone()])
    );
    let later = service.start(OWNER_ID, policy.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    let later = service.store.run(OWNER_ID, later.run.id).await.unwrap();
    assert_eq!(later.writes.len(), 1);
    assert_eq!(later.writes[0].status, WriteStatus::Uncertain);
    assert_eq!(*harness.gateway.received_batches.lock().unwrap(), batches);
    let lost = result
        .writes
        .iter()
        .find(|write| write.status == WriteStatus::Uncertain)
        .unwrap();
    let lost_key = lost.document.item_key.clone();
    assert!(
        service
            .store
            .resolve_attempt(OWNER_ID, run_id, lost.id, 2, AttemptAction::CheckAgain)
            .await
            .is_err()
    );
    service
        .store
        .resolve_attempt(OWNER_ID, run_id, lost.id, 1, AttemptAction::Acknowledge)
        .await
        .unwrap();
    assert!(!service.execute_next().await.unwrap());
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .insert(lost_key.clone(), 5);
    service
        .store
        .resolve_attempt(OWNER_ID, run_id, lost.id, 1, AttemptAction::CheckAgain)
        .await
        .unwrap();
    assert!(service.execute_next().await.unwrap());
    let confirmed = service.store.run(OWNER_ID, run_id).await.unwrap();
    assert_eq!(confirmed.run.status, RunStatus::Completed);
    assert_eq!(*harness.gateway.received_batches.lock().unwrap(), batches);
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .insert(lost_key.clone(), 0);
    let target = service.catalog.store.target(DESTINATION).await.unwrap();
    service
        .catalog
        .store
        .record(&target, &item(&lost_key, 0))
        .await
        .unwrap();
    let independent = service.start(OWNER_ID, policy.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    assert_eq!(
        service
            .store
            .run(OWNER_ID, independent.run.id)
            .await
            .unwrap()
            .run
            .status,
        RunStatus::Completed
    );
    assert_eq!(
        harness.gateway.received_batches.lock().unwrap()[2],
        vec![lost_key]
    );
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|w| w.outcome.as_deref() == Some("observed"))
            .count(),
        1
    );
    let applied = result
        .writes
        .iter()
        .find(|write| write.outcome.as_deref() == Some("changed"))
        .unwrap();
    let key = &applied.document.item_key;
    let target = service.catalog.store.target(DESTINATION).await.unwrap();
    let pool = harness.database.pool();
    let written_by = || {
        sqlx::query_scalar::<_, Uuid>(
            r#"
SELECT write_id
FROM catalog_field_origins
WHERE
    source_id = $1
    AND item_key = $2
    AND field_key ->> 'kind' = 'progress'
"#,
        )
        .bind(DESTINATION)
        .bind(key)
        .fetch_optional(&pool)
    };
    assert_eq!(written_by().await.unwrap(), Some(applied.id));
    service
        .catalog
        .store
        .record(&target, &item(key, 5))
        .await
        .unwrap();
    assert_eq!(written_by().await.unwrap(), Some(applied.id));
    service
        .catalog
        .store
        .record(&target, &item(key, 6))
        .await
        .unwrap();
    assert_eq!(written_by().await.unwrap(), None);
}

#[tokio::test]
async fn reassigned_item_cannot_confirm_an_earlier_dispatch_even_when_values_match() {
    recover_dispatch(true).await;
}

#[tokio::test]
async fn expired_dispatch_lease_is_recovered_by_reading_without_replaying() {
    recover_dispatch(false).await;
}

#[tokio::test]
async fn newly_declared_effect_prevents_delivery() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let run_id = harness.plan(&policy, false).await;
    *harness.gateway.drift.lock().unwrap() = true;
    assert!(service.execute_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run_id).await.unwrap();
    assert_eq!(result.writes.len(), 4);
    assert!(
        result
            .writes
            .iter()
            .all(|w| w.status == WriteStatus::Cancelled && w.attempts == 0)
    );
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn partial_state_readback_keeps_individual_receipts_without_replaying() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let edit = Edit {
        fields: vec![
            FieldValue {
                field: progress(),
                value: Some(ItemValue::Count(5)),
                changed_at: None,
            },
            FieldValue {
                field: Field::Status,
                value: Some(ItemValue::Status(trakkin::models::catalog::Status::Active)),
                changed_at: None,
            },
        ],
        lock: None,
    };
    let run = service
        .edit(OWNER_ID, DESTINATION, "10", edit)
        .await
        .unwrap()
        .run
        .id;
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run).await.unwrap();
    let write = &result.writes[0];
    assert_eq!(write.status, WriteStatus::Uncertain);
    assert_eq!(write.effect_receipts.len(), 2);
    assert!(
        write
            .effect_receipts
            .iter()
            .all(|r| r.confirmed == (r.field == Some(progress())))
    );
    assert!(!service.execute_next().await.unwrap());
    assert_eq!(harness.gateway.received_batches.lock().unwrap().len(), 1);
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn partial_native_reply_reads_back_only_the_omission() {
    let harness = Harness::scanned().await;
    *harness.gateway.partial.lock().unwrap() = true;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let run_id = harness.plan(&policy, false).await;
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run_id).await.unwrap();
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|w| w.status == WriteStatus::Applied)
            .count(),
        1
    );
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|w| w.status == WriteStatus::Uncertain)
            .count(),
        1
    );
    let batches = harness.gateway.received_batches.lock().unwrap();
    assert_eq!(batches.len(), 1);
    let reads = harness.gateway.reads.lock().unwrap();
    assert_eq!(reads.len(), 2);
    assert_eq!(reads[1], batches[0][1..]);
}
