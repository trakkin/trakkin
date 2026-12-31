use super::*;

#[tokio::test]
async fn complete_scan_does_not_replace_observations_made_after_it_started() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let queued = store.queue(OWNER_ID, DESTINATION).await.unwrap();
    assert_eq!(store.claim().await.unwrap().unwrap().id, queued.id);
    store.record(&target, &item("10", 9)).await.unwrap();
    store.record(&target, &item("99", 3)).await.unwrap();
    store.retire(&target, "20").await.unwrap();
    store
        .put_page(
            &target,
            queued.id,
            &[item("10", 0), item("20", 0)],
            &["99".into()],
            Some(ScanStatus::Complete),
        )
        .await
        .unwrap();
    let current = store.items(OWNER_ID, &[DESTINATION]).await.unwrap();
    let keys = current
        .iter()
        .map(|(_, item)| item.key.as_str())
        .collect::<Vec<_>>();
    assert_eq!(keys, ["10", "30", "40", "99"]);
    assert_eq!(
        current[0].1.state.as_ref().unwrap().value(&progress()),
        Some(&Some(ItemValue::Count(9)))
    );
}

#[tokio::test]
async fn unchanged_scans_refresh_only_sightings_and_reject_replayed_pages() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let pool = harness.database.pool();
    let sighting = async || {
        sqlx::query_as::<_, (i64, Option<Uuid>, time::OffsetDateTime)>(
            r#"
SELECT item.valid_from, seen.scan_id, seen.observed_at
FROM catalog_items item
JOIN catalog_sightings seen USING (source_id, item_key)
WHERE
    source_id = $1 AND item_key = '10'
"#,
        )
        .bind(DESTINATION)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let (valid_from, previous_scan, observed_at) = sighting().await;
    store.queue(OWNER_ID, DESTINATION).await.unwrap();
    let scan = store.claim().await.unwrap().unwrap();
    let item = store
        .items(OWNER_ID, &[DESTINATION])
        .await
        .unwrap()
        .into_iter()
        .find(|(_, item)| item.key == "10")
        .unwrap()
        .1;
    let page = std::slice::from_ref(&item);
    store
        .put_page(&target, scan.id, page, &[], None)
        .await
        .unwrap();
    let current = sighting().await;
    assert_eq!(current.0, valid_from);
    assert_ne!(current.1, previous_scan);
    assert_eq!(current.1, Some(scan.id));
    assert!(current.2 > observed_at);
    assert!(
        store
            .put_page(&target, scan.id, page, &[], Some(ScanStatus::Complete))
            .await
            .is_err()
    );
    assert_eq!(sighting().await, current);
    store
        .put_page(
            &target,
            scan.id,
            &[],
            &["10".into()],
            Some(ScanStatus::Complete),
        )
        .await
        .unwrap();
    assert_eq!(
        store.items(OWNER_ID, &[DESTINATION]).await.unwrap().len(),
        4
    );
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn duplicate_scan_keys_rollback_the_whole_page() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let before = store.items(OWNER_ID, &[DESTINATION]).await.unwrap();
    store.queue(OWNER_ID, DESTINATION).await.unwrap();
    let scan = store.claim().await.unwrap().unwrap();
    assert!(
        store
            .put_page(
                &target,
                scan.id,
                &[item("10", 8), item("20", 3), item("10", 4)],
                &[],
                Some(ScanStatus::Complete)
            )
            .await
            .is_err()
    );
    assert_eq!(before, store.items(OWNER_ID, &[DESTINATION]).await.unwrap());
    let status = store.latest(OWNER_ID, DESTINATION).await.unwrap().unwrap();
    assert_eq!(status.item_count, 0);
    assert!(status.last_complete_at.is_some());
}

#[tokio::test]
async fn a_scan_waits_out_a_rate_limit_but_not_an_unreasonable_one() {
    let harness = Harness::start().await;
    let store = &harness.service.catalog.store;
    for (delay, status) in [
        (Duration::from_millis(10), ScanStatus::Complete),
        (Duration::from_secs(3600), ScanStatus::Failed),
    ] {
        *harness.gateway.rate_limit.lock().unwrap() = Some(delay);
        harness.scan().await;
        let scan = store.latest(OWNER_ID, SOURCE).await.unwrap().unwrap();
        assert_eq!(scan.status, status);
    }
}

#[tokio::test]
async fn omitted_confirmation_is_not_absence() {
    let harness = Harness::scanned().await;
    *harness.gateway.scan_gap.lock().unwrap() = true;
    *harness.gateway.omit.lock().unwrap() = true;
    harness.scan().await;
    let scan = harness
        .service
        .catalog
        .store
        .latest(OWNER_ID, DESTINATION)
        .await
        .unwrap()
        .unwrap();
    let report = serde_json::to_value(scan).unwrap();
    assert_eq!(report["confirmationsPending"], true, "{report}");
    assert_eq!(
        harness
            .service
            .catalog
            .store
            .items(OWNER_ID, &[DESTINATION])
            .await
            .unwrap()
            .len(),
        4
    );
}

#[tokio::test]
async fn a_finished_scan_retires_only_confirmed_absences() {
    let harness = Harness::scanned().await;
    *harness.gateway.scan_gap.lock().unwrap() = true;
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .insert("40".into(), 3);
    let catalog = &harness.service.catalog;
    catalog.store.queue(OWNER_ID, DESTINATION).await.unwrap();
    assert!(catalog.scan_next().await.unwrap());
    let items = catalog.store.items(OWNER_ID, &[DESTINATION]).await.unwrap();
    assert_eq!(
        items
            .iter()
            .map(|(_, item)| item.key.as_str())
            .collect::<Vec<_>>(),
        ["10", "30", "40"]
    );
    assert_eq!(
        items[2].1.state.as_ref().unwrap().value(&progress()),
        Some(&Some(ItemValue::Count(3)))
    );
    assert_eq!(
        *harness.gateway.reads.lock().unwrap(),
        [vec!["20", "30", "40"]]
    );
}

#[tokio::test]
async fn retry_delays_survive_restart_and_success_restores_the_regular_schedule() {
    let harness = Harness::scanned().await;
    let pool = harness.database.pool();
    let catalog = &harness.service.catalog;
    let store = &catalog.store;
    for (delay, expected) in [(5400, 5400_i64), (0, 120)] {
        if delay > 0 {
            store.queue(OWNER_ID, SOURCE).await.unwrap();
        }
        *harness.gateway.rate_limit.lock().unwrap() = Some(Duration::from_secs(delay));
        assert!(catalog.scan_next().await.unwrap());
        store.recover().await.unwrap();
        assert!(!store.schedule_scans().await.unwrap());
        let scan = store.latest(OWNER_ID, SOURCE).await.unwrap().unwrap();
        assert!(scan.retry_at.is_some());
        let wait: i64 = sqlx::query_scalar(
            "SELECT extract(EPOCH FROM retry_at - finished_at)::bigint
FROM catalog_scans WHERE id = $1",
        )
        .bind(scan.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(wait, expected);
        sqlx::query("UPDATE catalog_scans SET retry_at = current_timestamp WHERE id = $1")
            .bind(scan.id)
            .execute(&pool)
            .await
            .unwrap();
        assert!(store.schedule_scans().await.unwrap());
        assert!(!store.schedule_scans().await.unwrap());
    }
    assert!(catalog.scan_next().await.unwrap());
    let latest = store.latest(OWNER_ID, SOURCE).await.unwrap().unwrap();
    assert_eq!(latest.status, ScanStatus::Complete);
    assert!(latest.retry_at.is_none());
    assert!(!store.schedule_scans().await.unwrap());
}

#[tokio::test]
async fn interrupted_scans_restart_with_fresh_sightings_after_discovery() {
    let harness = Harness::scanned().await;
    let catalog = &harness.service.catalog;
    let store = &catalog.store;
    store.queue(OWNER_ID, SOURCE).await.unwrap();
    let first = store.claim().await.unwrap().unwrap();
    let target = store.target(SOURCE).await.unwrap();
    store
        .put_page(&target, first.id, &[item("10", 5)], &[], None)
        .await
        .unwrap();
    store.recover().await.unwrap();
    let discovery =
        trakkin::storage::discovery::ConnectionDiscoveryStore::new(harness.database.pool());
    let job = discovery
        .enqueue(OWNER_ID, target.connection, Uuid::new_v4(), None)
        .await
        .unwrap();
    assert!(!store.schedule_scans().await.unwrap());
    discovery.finish(job.id, None).await.unwrap();
    assert!(store.schedule_scans().await.unwrap());
    assert!(catalog.scan_next().await.unwrap());
    let latest = store.latest(OWNER_ID, SOURCE).await.unwrap().unwrap();
    assert_ne!(latest.id, first.id);
    assert_eq!(latest.status, ScanStatus::Complete);
    assert_eq!(latest.item_count, 4);
}

#[tokio::test]
async fn unconfirmed_notifications_during_a_scan_request_one_follow_up() {
    let harness = Harness::scanned().await;
    let catalog = &harness.service.catalog;
    let store = &catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let key = store
        .callback_key(OWNER_ID, target.connection)
        .await
        .unwrap()
        .unwrap();
    *harness.gateway.scan_gap.lock().unwrap() = true;
    let notify = async || {
        catalog
            .callback(
                key,
                trakkin::adapters::provider::library::Callback {
                    media_type: vec![],
                    body: vec![],
                },
            )
            .await
            .unwrap()
    };
    assert_eq!(notify().await, 204);
    let first = store.claim().await.unwrap().unwrap();
    assert_eq!(notify().await, 204);
    assert_eq!(notify().await, 204);
    assert!(!store.schedule_scans().await.unwrap());
    store
        .put_page(&target, first.id, &[], &[], Some(ScanStatus::Complete))
        .await
        .unwrap();
    assert!(store.schedule_scans().await.unwrap());
    *harness.gateway.scan_gap.lock().unwrap() = false;
    assert!(catalog.scan_next().await.unwrap());
    assert!(!store.schedule_scans().await.unwrap());
    assert!(!catalog.scan_next().await.unwrap());
}

#[tokio::test]
async fn a_timer_starts_scans_and_nothing_else_does() {
    let harness = Harness::scanned().await;
    let pool = harness.database.pool();
    let store = &harness.service.catalog.store;
    harness.save(policy(true)).await;
    sqlx::query("UPDATE catalog_scans SET finished_at = current_timestamp - interval '1 month'")
        .execute(&pool)
        .await
        .unwrap();
    assert!(!store.schedule_scans().await.unwrap());

    let connection = catalog::connection_id(SOURCE);
    sqlx::query(
        "UPDATE connections
SET timer = '0 3 * * *', next_scan_at = current_timestamp WHERE id = $1",
    )
    .bind(connection)
    .execute(&pool)
    .await
    .unwrap();
    assert!(store.schedule_scans().await.unwrap());
    assert!(!store.schedule_scans().await.unwrap());
    assert_eq!(store.claim().await.unwrap().unwrap().source_id, SOURCE);
    assert!(store.claim().await.unwrap().is_none());
    let next: time::OffsetDateTime =
        sqlx::query_scalar("SELECT next_scan_at FROM connections WHERE id = $1")
            .bind(connection)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(next > time::OffsetDateTime::now_utc());
    assert_eq!(next.hour(), 3);
}

#[tokio::test]
async fn a_library_is_followed_while_an_automatic_policy_reads_from_it() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let followed = async || {
        let libraries = store.followed_sources().await.unwrap();
        libraries.iter().map(|key| key.source).collect::<Vec<_>>()
    };

    assert!(followed().await.is_empty());
    harness.save(policy(true)).await;
    assert_eq!(followed().await, [SOURCE]);
    sqlx::query("UPDATE connections SET follow = false")
        .execute(&harness.database.pool())
        .await
        .unwrap();
    assert!(followed().await.is_empty());
}

#[tokio::test]
async fn a_broken_library_is_retried_for_good_only_with_a_timer() {
    let harness = Harness::scanned().await;
    let pool = harness.database.pool();
    let catalog = &harness.service.catalog;
    for timer in [None, Some("0 3 * * *")] {
        sqlx::query(
            "UPDATE connections
SET
    timer = $1,
    next_scan_at
    = CASE WHEN $1 IS NOT NULL THEN current_timestamp + interval '1 day' END",
        )
        .bind(timer)
        .execute(&pool)
        .await
        .unwrap();
        for (retries, expected) in [(5, true), (6, timer.is_some())] {
            catalog.store.queue(OWNER_ID, SOURCE).await.unwrap();
            sqlx::query("UPDATE catalog_scans SET retries = $1 WHERE status = 'queued'")
                .bind(retries)
                .execute(&pool)
                .await
                .unwrap();
            *harness.gateway.rate_limit.lock().unwrap() = Some(Duration::from_secs(3600));
            assert!(catalog.scan_next().await.unwrap());
            let scan = catalog.store.latest(OWNER_ID, SOURCE).await.unwrap();
            let scan = scan.unwrap();
            assert_eq!(scan.status, ScanStatus::Failed);
            assert_eq!(scan.retry_at.is_some(), expected, "{timer:?} {retries}");
        }
    }
}
