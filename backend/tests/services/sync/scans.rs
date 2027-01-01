use std::slice;

use time::OffsetDateTime;
use trakkin::storage::{catalog::Scan, discovery::DiscoveryStore};

use super::*;

async fn latest(store: &CatalogStore, library: Uuid) -> Scan {
    store.latest(ADMIN_ID, library).await.unwrap().unwrap()
}

async fn items(store: &CatalogStore) -> Vec<Item> {
    let items = store.items(ADMIN_ID, &[DESTINATION]).await.unwrap();
    items.into_iter().map(|(_, item)| item).collect()
}

fn keys(items: &[Item]) -> Vec<&str> {
    items.iter().map(|item| item.key.as_str()).collect()
}

fn watched(item: &Item) -> Option<&Option<ItemValue>> {
    item.state.as_ref().unwrap().value(&progress())
}

#[tokio::test]
async fn a_scan_does_not_replace_what_was_observed_after_it_started() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let queued = store.queue(ADMIN_ID, DESTINATION).await.unwrap();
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
    let current = items(store).await;
    assert_eq!(keys(&current), ["10", "30", "40", "99"]);
    assert_eq!(watched(&current[0]), Some(&Some(ItemValue::Count(9))));
}

#[tokio::test]
async fn an_unchanged_page_only_updates_sightings_and_a_rejected_page_changes_nothing() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let sighting = async || {
        sqlx::query_as::<_, (i64, Option<Uuid>, OffsetDateTime)>(
            r#"
SELECT item.valid_from, seen.scan_id, seen.observed_at
FROM catalog_items item
JOIN catalog_sightings seen USING (library_id, item_key)
WHERE library_id = $1 AND item_key = '10'
"#,
        )
        .bind(DESTINATION)
        .fetch_one(&harness.database.pool)
        .await
        .unwrap()
    };
    let (valid_from, previous_scan, observed_at) = sighting().await;
    store.queue(ADMIN_ID, DESTINATION).await.unwrap();
    let scan = store.claim().await.unwrap().unwrap();
    let before = items(store).await;
    let page = slice::from_ref(&before[0]);
    let first = store.put_page(&target, scan.id, page, &[], None).await;
    first.unwrap();
    let current = sighting().await;
    assert_eq!(current.0, valid_from);
    assert_ne!(current.1, previous_scan);
    assert_eq!(current.1, Some(scan.id));
    assert!(current.2 > observed_at);

    let complete = Some(ScanStatus::Complete);
    let duplicates = [item("20", 8), item("30", 3), item("20", 4)];
    for page in [page, &duplicates] {
        let rejected = store.put_page(&target, scan.id, page, &[], complete).await;
        assert!(rejected.is_err());
        assert_eq!(sighting().await, current);
        assert_eq!(items(store).await, before);
        assert_eq!(latest(store, DESTINATION).await.item_count, 1);
    }
    let seen = ["10".into()];
    let last = store.put_page(&target, scan.id, &[], &seen, complete).await;
    last.unwrap();
    assert_eq!(items(store).await.len(), 4);
}

#[tokio::test]
async fn a_scan_waits_out_a_rate_limit_but_not_an_unreasonable_one() {
    let harness = Harness::start().await;
    for (delay, status) in [
        (Duration::from_millis(10), ScanStatus::Complete),
        (Duration::from_secs(3600), ScanStatus::Failed),
    ] {
        *harness.gateway.rate_limit.lock().unwrap() = Some(delay);
        harness.scan().await;
        let scan = latest(&harness.service.catalog.store, SOURCE).await;
        assert_eq!(scan.status, status);
    }
}

#[tokio::test]
async fn an_item_missing_from_a_scan_stays_until_its_absence_is_confirmed() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    *harness.gateway.scan_gap.lock().unwrap() = true;
    *harness.gateway.omit.lock().unwrap() = true;
    sync::scan(&harness.service.catalog, [DESTINATION]).await;
    let scan = latest(store, DESTINATION).await;
    assert_eq!(scan.confirmations_pending, Some(true));
    assert_eq!(items(store).await.len(), 4);

    *harness.gateway.omit.lock().unwrap() = false;
    harness.gateway.set_progress(["40"], 3);
    sync::scan(&harness.service.catalog, [DESTINATION]).await;
    let current = items(store).await;
    assert_eq!(keys(&current), ["10", "30", "40"]);
    assert_eq!(watched(&current[2]), Some(&Some(ItemValue::Count(3))));
    let reads = harness.gateway.reads.lock().unwrap();
    assert_eq!(reads.last().unwrap(), &["20", "30", "40"]);
}

#[tokio::test]
async fn a_rate_limited_scan_is_retried_when_the_provider_asks_even_after_a_restart() {
    let harness = Harness::scanned().await;
    let pool = &harness.database.pool;
    let catalog = &harness.service.catalog;
    let store = &catalog.store;
    store.queue(ADMIN_ID, SOURCE).await.unwrap();
    for (delay, expected) in [(5400, 5400_i64), (0, 120)] {
        *harness.gateway.rate_limit.lock().unwrap() = Some(Duration::from_secs(delay));
        assert!(catalog.scan_next().await.unwrap());
        store.requeue_interrupted().await.unwrap();
        assert!(!store.schedule_scans().await.unwrap());
        let scan = latest(store, SOURCE).await;
        let wait = sqlx::query_scalar::<_, i64>(
            r#"
SELECT extract(EPOCH FROM retry_at - finished_at)::bigint
FROM catalog_scans WHERE id = $1
"#,
        )
        .bind(scan.id)
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(wait, expected);
        sqlx::query("UPDATE catalog_scans SET retry_at = current_timestamp WHERE id = $1")
            .bind(scan.id)
            .execute(pool)
            .await
            .unwrap();
        assert!(store.schedule_scans().await.unwrap());
        assert!(!store.schedule_scans().await.unwrap());
    }
    assert!(catalog.scan_next().await.unwrap());
    let scan = latest(store, SOURCE).await;
    assert_eq!(scan.status, ScanStatus::Complete);
    assert!(scan.retry_at.is_none());
    assert!(!store.schedule_scans().await.unwrap());
}

#[tokio::test]
async fn an_interrupted_scan_starts_over_once_discovery_is_done() {
    let harness = Harness::scanned().await;
    let catalog = &harness.service.catalog;
    let store = &catalog.store;
    store.queue(ADMIN_ID, SOURCE).await.unwrap();
    let first = store.claim().await.unwrap().unwrap();
    let target = store.target(SOURCE).await.unwrap();
    let page = [item("10", 5)];
    let saved = store.put_page(&target, first.id, &page, &[], None).await;
    saved.unwrap();
    store.requeue_interrupted().await.unwrap();
    let discovery = DiscoveryStore::new(harness.database.pool.clone());
    let job = discovery
        .queue(ADMIN_ID, target.connection, None)
        .await
        .unwrap();
    assert!(!store.schedule_scans().await.unwrap());
    discovery.finish(job.id, None).await.unwrap();
    assert!(store.schedule_scans().await.unwrap());
    assert!(catalog.scan_next().await.unwrap());
    let scan = latest(store, SOURCE).await;
    assert_ne!(scan.id, first.id);
    assert_eq!(scan.status, ScanStatus::Complete);
    assert_eq!(scan.item_count, 4);
}

#[tokio::test]
async fn notifications_during_a_scan_request_one_more_scan() {
    let harness = Harness::scanned().await;
    let catalog = &harness.service.catalog;
    let store = &catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let key = store.callback_key(ADMIN_ID, target.connection).await;
    let key = key.unwrap().unwrap();
    *harness.gateway.scan_gap.lock().unwrap() = true;
    let notify = async || {
        let callback = Callback {
            media_type: Vec::new(),
            body: Vec::new(),
        };
        assert_eq!(catalog.callback(key, callback).await.unwrap(), 204);
    };
    notify().await;
    let first = store.claim().await.unwrap().unwrap();
    notify().await;
    notify().await;
    assert!(!store.schedule_scans().await.unwrap());
    let complete = Some(ScanStatus::Complete);
    let finished = store.put_page(&target, first.id, &[], &[], complete).await;
    finished.unwrap();
    assert!(store.schedule_scans().await.unwrap());
    *harness.gateway.scan_gap.lock().unwrap() = false;
    assert!(catalog.scan_next().await.unwrap());
    assert!(!store.schedule_scans().await.unwrap());
    assert!(!catalog.scan_next().await.unwrap());
}

#[tokio::test]
async fn a_timer_runs_independently_of_automatic_scans() {
    let harness = Harness::scanned().await;
    let pool = &harness.database.pool;
    let store = &harness.service.catalog.store;
    harness
        .execute("UPDATE connections SET automatic = FALSE")
        .await;
    harness
        .execute("UPDATE catalog_scans SET finished_at = current_timestamp - INTERVAL '1 month'")
        .await;
    assert!(!store.schedule_scans().await.unwrap());

    let connection = catalog::connection_id(SOURCE);
    sqlx::query(
        r#"
UPDATE connections SET timer = '0 3 * * *', next_scan_at = current_timestamp
WHERE id = $1
"#,
    )
    .bind(connection)
    .execute(pool)
    .await
    .unwrap();
    assert!(store.schedule_scans().await.unwrap());
    assert!(!store.schedule_scans().await.unwrap());
    assert_eq!(store.claim().await.unwrap().unwrap().library_id, SOURCE);
    assert!(store.claim().await.unwrap().is_none());
    let next = sqlx::query_scalar::<_, OffsetDateTime>(
        "SELECT next_scan_at FROM connections WHERE id = $1",
    )
    .bind(connection)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(next > OffsetDateTime::now_utc());
    assert_eq!(next.hour(), 3);
}

#[tokio::test]
async fn automatic_scans_use_the_provider_interval_and_stream_without_a_policy() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let followed = async || {
        let libraries = store.followed_libraries().await.unwrap();
        libraries
            .iter()
            .map(|key| key.library_id)
            .collect::<Vec<_>>()
    };
    assert!(followed().await.is_empty());
    sqlx::query(
        r#"
UPDATE catalog_library_updates
SET profile = profile || $2
WHERE library_id = $1
"#,
    )
    .bind(SOURCE)
    .bind(serde_json::json!({"follow": "checks for plays", "scanIntervalSeconds": 43200}))
    .execute(&harness.database.pool)
    .await
    .unwrap();
    assert_eq!(followed().await, [SOURCE]);
    harness
        .execute("UPDATE catalog_scans SET finished_at = current_timestamp - INTERVAL '13 hours'")
        .await;
    assert!(store.schedule_scans().await.unwrap());
    assert_eq!(store.claim().await.unwrap().unwrap().library_id, SOURCE);
    assert!(store.claim().await.unwrap().is_none());
    harness
        .execute("UPDATE connections SET automatic = FALSE")
        .await;
    assert!(followed().await.is_empty());
    harness
        .execute(
            r#"
UPDATE catalog_scans
SET finished_at = current_timestamp - INTERVAL '25 hours'
WHERE status = 'complete'
"#,
        )
        .await;
    assert!(!store.schedule_scans().await.unwrap());
    harness
        .execute("UPDATE connections SET automatic = TRUE")
        .await;
    assert!(store.schedule_scans().await.unwrap());
}

#[tokio::test]
async fn only_manual_connections_stop_retrying_after_six_failures() {
    let harness = Harness::scanned().await;
    let pool = &harness.database.pool;
    let catalog = &harness.service.catalog;
    for timer in [None, Some("0 3 * * *")] {
        sqlx::query(
            r#"
UPDATE connections SET
    automatic = FALSE, timer = $1,
    next_scan_at
    = CASE WHEN $1 IS NOT NULL THEN current_timestamp + INTERVAL '1 day' END
"#,
        )
        .bind(timer)
        .execute(pool)
        .await
        .unwrap();
        for (retries, expected) in [(5, true), (6, timer.is_some())] {
            catalog.store.queue(ADMIN_ID, SOURCE).await.unwrap();
            sqlx::query("UPDATE catalog_scans SET retries = $1 WHERE status = 'queued'")
                .bind(retries)
                .execute(pool)
                .await
                .unwrap();
            *harness.gateway.rate_limit.lock().unwrap() = Some(Duration::from_secs(3600));
            assert!(catalog.scan_next().await.unwrap());
            let scan = latest(&catalog.store, SOURCE).await;
            assert_eq!(scan.status, ScanStatus::Failed);
            assert_eq!(scan.retry_at.is_some(), expected, "{timer:?} {retries}");
        }
    }
}
