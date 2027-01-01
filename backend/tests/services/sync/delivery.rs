use super::*;

const EXPIRE_LEASES: &str =
    "UPDATE sync_deliveries SET expires_at = current_timestamp - INTERVAL '1 second'";

#[tokio::test]
async fn a_change_without_a_reply_is_read_back_and_never_sent_twice() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let store = &service.store;
    let policy = harness.save(policy(false)).await;
    let run = harness.plan(&policy, false).await;
    let lease = store.claim_delivery().await.unwrap().unwrap();
    assert!(store.claim_delivery().await.unwrap().is_none());
    let claimed = store.claim_writes(&lease, 2).await.unwrap();
    assert_eq!(claimed.len(), 2);
    for write in claimed {
        assert_eq!((write.attempts, write.status), (0, WriteStatus::Queued));
    }
    harness.execute(EXPIRE_LEASES).await;

    // The reply to the first batch is lost after its first change was made.
    let result = harness.deliver(&run).await;
    assert_eq!(result.run.status, RunStatus::Failed);
    assert_eq!(count(&result, WriteStatus::Applied), 3);
    assert_eq!(count(&result, WriteStatus::Uncertain), 1);
    let with_outcome = |outcome: &str| {
        let mut writes = result.writes.iter();
        writes.find(|write| write.outcome.as_deref() == Some(outcome))
    };
    assert!(with_outcome("observed").is_some());
    let batches = harness.gateway.batches();
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
    let mut sent = batches[0].clone();
    sent.sort();
    let reads = harness.gateway.reads.lock().unwrap().clone();
    assert!(reads.windows(2).any(|reads| reads == [&sent[..], &sent]));

    let later = harness.plan(&policy, false).await;
    let later = harness.deliver(&later).await;
    assert_eq!(later.writes.len(), 1);
    assert_eq!(later.writes[0].status, WriteStatus::Uncertain);
    assert_eq!(harness.gateway.batches(), batches);

    let mut writes = result.writes.iter();
    let lost = writes.find(|write| write.status == WriteStatus::Uncertain);
    let lost = lost.unwrap();
    let key = lost.document.item_key.as_str();
    let resolve =
        |attempt, action| store.resolve_attempt(ADMIN_ID, run.run.id, lost.id, attempt, action);
    assert!(resolve(2, AttemptAction::CheckAgain).await.is_err());
    resolve(1, AttemptAction::Acknowledge).await.unwrap();
    assert!(!service.execute_next().await.unwrap());
    harness.gateway.set_progress([key], 5);
    resolve(1, AttemptAction::CheckAgain).await.unwrap();
    let confirmed = harness.deliver(&run).await;
    assert_eq!(confirmed.run.status, RunStatus::Completed);
    assert_eq!(harness.gateway.batches(), batches);

    // Once it is settled, a new difference is sent again.
    harness.gateway.set_progress([key], 0);
    harness.record(DESTINATION, &item(key, 0)).await;
    let independent = harness.plan(&policy, false).await;
    let independent = harness.deliver(&independent).await;
    assert_eq!(independent.run.status, RunStatus::Completed);
    assert_eq!(harness.gateway.batches()[2], [key]);

    let applied = with_outcome("changed").unwrap();
    let key = &applied.document.item_key;
    let written_by = async || {
        sqlx::query_scalar::<_, Uuid>(
            r#"
SELECT write_id
FROM catalog_field_origins
WHERE
    library_id = $1
    AND item_key = $2
    AND field_key ->> 'kind' = 'progress'
"#,
        )
        .bind(DESTINATION)
        .bind(key)
        .fetch_optional(&harness.database.pool)
        .await
        .unwrap()
    };
    assert_eq!(written_by().await, Some(applied.id));
    for (count, origin) in [(5, Some(applied.id)), (6, None)] {
        harness.record(DESTINATION, &item(key, count)).await;
        assert_eq!(written_by().await, origin);
    }
}

#[tokio::test]
async fn a_replaced_item_cannot_confirm_an_earlier_change_even_with_the_same_value() {
    let harness = Harness::scanned().await;
    let store = &harness.service.store;
    let policy = harness.save(policy(false)).await;
    let run = harness.plan(&policy, false).await;
    let lease = store.claim_delivery().await.unwrap().unwrap();
    let writes = store.claim_writes(&lease, 2).await.unwrap();
    let ids = writes.iter().map(|write| write.id).collect::<Vec<_>>();
    let started = harness
        .service
        .mark_dispatched(&lease, &ids, &[])
        .await
        .unwrap();
    assert_eq!(started.attempts.len(), 2);

    let keys = writes.iter().map(|write| write.document.item_key.as_str());
    harness.gateway.set_progress(keys, 5);
    let key = &writes[0].document.item_key;
    *harness.gateway.reassigned.lock().unwrap() = Some(key.clone());
    let replacement = ContentAddress::reference("example.tracker://media/replacement");
    let replacement = Item {
        addresses: vec![replacement],
        ..item(key, 5)
    };
    harness.record(DESTINATION, &replacement).await;
    harness.execute(EXPIRE_LEASES).await;
    assert!(harness.service.execute_next().await.unwrap());
    let result = harness.run(run.run.id).await;
    assert_eq!(result.run.status, RunStatus::Applying);
    assert_eq!(count(&result, WriteStatus::Applied), 1);
    assert_eq!(count(&result, WriteStatus::Uncertain), 1);
    assert!(harness.gateway.batches().is_empty());
}

#[tokio::test]
async fn each_field_of_a_half_made_change_has_its_own_receipt() {
    let harness = Harness::scanned().await;
    let edit = Edit {
        fields: vec![
            value(progress(), ItemValue::Count(5)),
            value(Field::Status, ItemValue::Status(Status::Active)),
        ],
        lock: None,
    };
    let edited = harness.service.edit(ADMIN_ID, DESTINATION, "10", edit);
    let result = harness.deliver(&edited.await.unwrap()).await;
    let write = &result.writes[0];
    assert_eq!(write.status, WriteStatus::Uncertain);
    assert_eq!(write.effect_receipts.len(), 2);
    for receipt in &write.effect_receipts {
        assert_eq!(receipt.confirmed, receipt.field == Some(progress()));
    }
    assert_eq!(harness.gateway.batches().len(), 1);
}

#[tokio::test]
async fn only_changes_missing_from_a_reply_are_read_back() {
    let harness = Harness::scanned().await;
    *harness.gateway.partial.lock().unwrap() = true;
    let policy = harness.save(policy(false)).await;
    let run = harness.plan(&policy, false).await;
    assert!(harness.service.execute_next().await.unwrap());
    let result = harness.run(run.run.id).await;
    assert_eq!(count(&result, WriteStatus::Applied), 1);
    assert_eq!(count(&result, WriteStatus::Uncertain), 1);
    let batches = harness.gateway.batches();
    assert_eq!(batches.len(), 1);
    let reads = harness.gateway.reads.lock().unwrap();
    assert_eq!(reads.len(), 2);
    assert_eq!(reads[1], batches[0][1..]);
}
