use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use tracing_subscriber::{Layer, prelude::*};

use super::{CatalogStore, DatabaseRuntime, OWNER_ID, SOURCE, ScanStatus, catalog, item};
use crate::support::database::prepared_directory;

static SQL: Queries = Queries(AtomicU64::new(0));

struct Queries(AtomicU64);

impl<S: tracing::Subscriber> Layer<S> for &'static Queries {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() == "sqlx::query" {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[tokio::test]
#[ignore = "measure overlapping policies and 100,001 independent roots"]
async fn database_policy_costs() {
    use trakkin::{
        models::catalog::{Field, FieldValue, ItemValue, Status},
        services::sync::{Edit, Resolver, Selected, Selection},
        storage::sync::LockMode,
    };

    use super::{DESTINATION, Harness, policy, progress};
    let subscriber = tracing_subscriber::registry().with(
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_filter(tracing_subscriber::filter::filter_fn(|metadata| {
                metadata.target().contains("services::sync")
            })),
    );
    let _guard = tracing::subscriber::set_default(subscriber);
    let harness = Harness::start().await;
    let service = &harness.service;
    let store = &service.catalog.store;
    let status = |status| FieldValue {
        field: Field::Status,
        value: Some(ItemValue::Status(status)),
        changed_at: None,
    };
    let fill = |source, n: usize| async move {
        let target = store.target(source).await.unwrap();
        store.queue(OWNER_ID, source).await.unwrap();
        let scan = store.claim().await.unwrap().unwrap();
        for first in (0..n).step_by(500) {
            let last = (first + 500).min(n);
            let page = (first..last)
                .map(|i| {
                    let mut entry = item(&i.to_string(), if source == SOURCE { 5 } else { 0 });
                    entry
                        .state
                        .as_mut()
                        .unwrap()
                        .fields
                        .push(status(if source == SOURCE {
                            Status::Active
                        } else {
                            Status::Planning
                        }));
                    entry
                })
                .collect::<Vec<_>>();
            store
                .put_page(
                    &target,
                    scan.id,
                    &page,
                    &[],
                    (last == n).then_some(ScanStatus::Complete),
                )
                .await
                .unwrap();
        }
    };
    let n = 2000;
    fill(SOURCE, n).await;
    fill(DESTINATION, n).await;
    let mut both = policy(true);
    both.request.selections.push(Selected {
        data: Selection::Status,
        resolver: Resolver::Precedence,
    });
    service
        .save_policy(OWNER_ID, None, both.clone())
        .await
        .unwrap();
    let sample = |label: &str, at: Instant| {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let peak = status
            .lines()
            .find(|line| line.starts_with("VmHWM:"))
            .unwrap_or_default();
        eprintln!(
            "policy {label} elapsed={:?} profiles={} lookups={} {peak}",
            at.elapsed(),
            harness.gateway.descriptions.swap(0, Ordering::Relaxed),
            harness.gateway.lookups.lock().unwrap().len()
        );
    };
    sample("save", Instant::now());
    let at = Instant::now();
    let preview = service
        .preview_request(OWNER_ID, &both.request)
        .await
        .unwrap();
    assert_eq!(preview.writes.len(), n);
    assert!(preview.writes.iter().all(|w| w.fields.len() == 2
        && w.contributors.len() == 2
        && w.fields.iter().all(|v| {
            w.contributors
                .iter()
                .any(|c| c.destination_field.as_ref() == Some(&v.field))
        })));
    sample("single", at);
    let at = Instant::now();
    let progress_only = policy(false);
    let (first, second) = tokio::join!(
        service.preview_request(OWNER_ID, &both.request),
        service.preview_request(OWNER_ID, &progress_only.request)
    );
    assert_eq!(first.unwrap().writes.len(), n);
    assert_eq!(second.unwrap().writes.len(), n);
    sample("overlapping previews", at);
    let at = Instant::now();
    let edit = service
        .edit(
            OWNER_ID,
            DESTINATION,
            "10",
            Edit {
                fields: vec![
                    status(Status::Paused),
                    FieldValue {
                        field: progress(),
                        value: Some(ItemValue::Count(4)),
                        changed_at: None,
                    },
                ],
                lock: Some(LockMode::UntilSourcesChange),
            },
        )
        .await
        .unwrap();
    assert_eq!(edit.writes[0].document.locks.len(), 2);
    service.store.cancel(OWNER_ID, edit.run.id).await.unwrap();
    sample("two-field baseline", at);
    fill(SOURCE, 100_001).await;
    let at = Instant::now();
    let large = service
        .preview_request(OWNER_ID, &both.request)
        .await
        .unwrap();
    assert_eq!(large.writes.len(), n);
    assert_eq!(harness.gateway.descriptions.load(Ordering::Relaxed), 0);
    assert!(harness.gateway.lookups.lock().unwrap().is_empty());
    sample("100001 independent roots", at);
    assert!(harness.gateway.reads.lock().unwrap().is_empty());
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "full account scans; set TRAKKIN_APP_TEST_ITEMS and use only a fresh disposable database"]
async fn account_costs() {
    let subscriber = tracing_subscriber::registry().with(&SQL);
    let _guard = tracing::subscriber::set_default(subscriber);
    let n = std::env::var("TRAKKIN_APP_TEST_ITEMS").map_or(1000, |n| n.parse::<usize>().unwrap());
    let directory = prepared_directory().await;
    let external = std::env::var("TRAKKIN_APP_TEST_DISPOSABLE_PG").ok();
    let database = match &external {
        None => DatabaseRuntime::start(directory.path()).await.unwrap(),
        Some(url) => DatabaseRuntime::connect(url).await.unwrap(),
    };
    let pool = database.pool();
    catalog::seed(&pool).await;
    let store = CatalogStore::new(pool.clone());
    let target = store.target(SOURCE).await.unwrap();
    let mut items = (0..n).map(|i| item(&i.to_string(), 1)).collect::<Vec<_>>();
    for (pass, percent) in [100, 0, 1, 100].into_iter().enumerate() {
        let changed = n * percent / 100;
        for (i, entry) in items.iter_mut().take(changed).enumerate() {
            *entry = item(&i.to_string(), pass as u32 + 1);
        }
        let input_bytes = serde_json::to_vec(&items).unwrap().len();
        let lsn: String = sqlx::query_scalar("SELECT pg_current_wal_insert_lsn()::text")
            .fetch_one(&pool)
            .await
            .unwrap();
        store.queue(OWNER_ID, SOURCE).await.unwrap();
        let scan = store.claim().await.unwrap().unwrap();
        let start = Instant::now();
        let mut page_us = Vec::new();
        let mut wait_us = Vec::new();
        SQL.0.store(0, Ordering::Relaxed);
        let mut chunks = items.chunks(500).peekable();
        while let Some(page) = chunks.next() {
            let wait = Instant::now();
            drop(pool.acquire().await.unwrap());
            wait_us.push(wait.elapsed().as_micros());
            let clock = Instant::now();
            store
                .put_page(
                    &target,
                    scan.id,
                    page,
                    &[],
                    chunks.peek().is_none().then_some(ScanStatus::Complete),
                )
                .await
                .unwrap();
            page_us.push(clock.elapsed().as_micros());
        }
        let elapsed = start.elapsed();
        let sql = SQL.0.load(Ordering::Relaxed);
        page_us.sort_unstable();
        wait_us.sort_unstable();
        let wal: i64 = sqlx::query_scalar(
            "SELECT pg_wal_lsn_diff(pg_current_wal_insert_lsn(), $1::text::pg_lsn)::bigint",
        )
        .bind(lsn)
        .fetch_one(&pool)
        .await
        .unwrap();
        let activity: i64 =
            sqlx::query_scalar("SELECT count(*) FROM activity WHERE kind = 'change'")
                .fetch_one(&pool)
                .await
                .unwrap();
        let (count, digest): (i64, String) = sqlx::query_as(
            r#"
SELECT
    count(*) AS total,
    md5(string_agg(md5(document::text), '' ORDER BY item_key)) AS digest
FROM catalog_items JOIN catalog_sightings USING (source_id, item_key)
WHERE tracked AND removed_at IS NULL AND scan_id = $1
"#,
        )
        .bind(scan.id)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, n as i64);
        assert_eq!(
            activity,
            match pass {
                0 | 1 => 0,
                2 => n / 100,
                _ => n + n / 100,
            } as i64
        );
        let report = serde_json::json!({"n":n,"pass":pass,"pct":percent,"external":external.is_some(),"sql":sql,"bytes":input_bytes,"wal":wal,"change_events":activity,"page_p50_us":page_us[page_us.len()/2],"page_p95_us":page_us[page_us.len()*95/100],"acquire_probe_p95_us":wait_us[wait_us.len()*95/100],"scan_ms":elapsed.as_millis(),"digest":digest});
        eprintln!("account {report}");
    }
    database.shutdown().await.unwrap();
}
