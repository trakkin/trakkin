use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use serde_json::json;
use tempfile::tempdir_in;
use tokio::process::Command;
use trakkin::{
    models::mappings::{
        DecideMapping, LOCAL_SOURCE, QueryMappings, ResolveMappingUnits, SaveMapping,
        SaveMappingSource, TargetMapping, TargetMappingSource,
    },
    storage::mappings::{MappingStore, MappingUpdates},
};
use trakkin_fixtures::git::{GitServer, claim_id};
use trakkin_mappings_corpus::{Corpus, Edit, GitRepository, Patch};
use trakkin_mappings_language::{Record, parse};

use crate::support::{
    database::prepared_directory,
    mappings::{self, add_git_source, mapping_query, mapping_source},
};

#[tokio::test]
async fn third_party_axes_accept_a_local_veto_and_independent_removal() {
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    let remote = tempfile::tempdir().unwrap();
    let repository = if let Some(path) = std::env::var_os("TRAKKIN_APP_TEST_LOOM") {
        let served = remote.path().join("community");
        assert!(
            Command::new("git")
                .args(["clone", "--bare", "--quiet"])
                .arg(path)
                .arg(&served)
                .status()
                .await
                .unwrap()
                .success()
        );
        GitServer::serve(remote.path(), served).await
    } else {
        let repository = GitServer::open(remote.path()).await;
        repository.commit("loom.example://bolt/1 :: pick(pick=1..3) <=> pattern.example://cloth/2 :: row(row=4..6)").await;
        repository
    };
    let source_id = add_git_source(&store, &repository.remote).await;
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    MappingUpdates::new(store.clone())
        .poll_due(now)
        .await
        .unwrap();
    let source = mapping_source(&store, &source_id).await;
    assert_eq!(source.cached_records, 1, "{:?}", source.last_error);
    let page = store.query(mapping_query()).await.unwrap();
    let claim = &page.items[0];
    assert!(claim.canonical_statement.contains("pick(pick=1..3)"));
    assert_eq!(claim.selected_source, source.id);
    let veto = store
        .decide(DecideMapping {
            expected_fingerprint: page.fingerprint,
            claim_id: claim.claim_id.clone(),
            rejected: true,
        })
        .await
        .unwrap();
    assert_eq!(veto.rejected, 1);
    let reverted = store
        .revert(TargetMapping {
            expected_fingerprint: veto.fingerprint,
            claim_id: claim.claim_id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(reverted.active, 1);
    store
        .delete_source(TargetMappingSource {
            expected_fingerprint: reverted.fingerprint,
            id: source.id,
        })
        .await
        .unwrap();
    assert_eq!(store.state().await.unwrap().records, 0);
    database.shutdown().await.unwrap();
}

async fn postgres_bytes(pool: &sqlx::PgPool) -> u64 {
    sqlx::query_scalar::<_, i64>("SELECT pg_database_size(current_database())")
        .fetch_one(pool)
        .await
        .unwrap() as u64
}

fn wal_bytes(directory: &Path) -> u64 {
    std::fs::read_dir(directory.join("postgres/data/pg_wal"))
        .unwrap()
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .filter(|metadata| metadata.is_file())
        .map(|metadata| metadata.len())
        .sum()
}

fn reference(side: &str, index: usize) -> String {
    format!("scale.{side}://work/{index:07}")
}

fn rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find_map(|line| {
            line.strip_prefix("VmRSS:")
                .and_then(|value| value.split_whitespace().next()?.parse().ok())
        })
        .unwrap_or(0)
}

fn peak_rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap_or_default()
        .lines()
        .find_map(|line| {
            line.strip_prefix("VmHWM:")
                .and_then(|value| value.split_whitespace().next()?.parse().ok())
        })
        .unwrap_or(0)
}

fn child_git_rss_kib() -> u64 {
    let mut total = 0;
    if let Ok(tasks) = std::fs::read_dir("/proc/self/task") {
        for task in tasks.flatten() {
            if let Ok(children) = std::fs::read_to_string(task.path().join("children")) {
                for child in children.split_whitespace() {
                    if std::fs::read_to_string(format!("/proc/{child}/comm"))
                        .is_ok_and(|name| name.trim() == "git")
                    {
                        total += std::fs::read_to_string(format!("/proc/{child}/status"))
                            .unwrap_or_default()
                            .lines()
                            .find_map(|line| {
                                line.strip_prefix("VmRSS:").and_then(|value| {
                                    value.split_whitespace().next()?.parse::<u64>().ok()
                                })
                            })
                            .unwrap_or(0);
                    }
                }
            }
        }
    }
    total
}

fn record(index: usize) -> Record {
    let statement = format!(
        "# Scale fixture {index:07}: {}\n{} <=> {}",
        "A persistent corpus remains independent of the personal catalog. ".repeat(3),
        reference("left", index),
        reference("right", index)
    );
    parse(&statement).unwrap().into_records().pop().unwrap()
}

#[tokio::test]
async fn removing_and_restoring_a_source_preserves_local_mappings() {
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    let remote = tempfile::tempdir().unwrap();
    let repository = GitServer::open(remote.path()).await;
    repository
        .commit(
            "fixture.a://item/1 <=> fixture.b://item/1
fixture.a://item/2 => fixture.b://item/2
# Different works
fixture.a://item/3 !<=> fixture.b://item/3",
        )
        .await;
    store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: "fixture.e://item/1 <=> fixture.f://item/1".into(),
            replaces: None,
        })
        .await
        .unwrap();
    let local = store.query(mapping_query()).await.unwrap().items;
    let endpoint = |key: &str| QueryMappings {
        endpoint: Some(key.into()),
        ..mapping_query()
    };
    let secondary = endpoint("fixture.b://item/2");
    let replacement = endpoint("fixture.b://item/4");
    let source = add_git_source(&store, &repository.remote).await;
    let updates = MappingUpdates::new(store.clone());
    let mut now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    updates.poll_due(now).await.unwrap();
    let state = store.state().await.unwrap();
    assert_eq!((state.records, state.rejected), (4, 1));
    let page = store.query(secondary.clone()).await.unwrap();
    assert_eq!(page.items[0].selected_source, source);

    repository
        .commit(
            "fixture.a://item/1 <=> fixture.b://item/1
fixture.a://item/2 => fixture.b://item/4
fixture.c://item/1 <=> fixture.d://item/1",
        )
        .await;
    now += time::Duration::seconds(61);
    updates.poll_due(now).await.unwrap();
    let state = store.state().await.unwrap();
    assert_eq!((state.records, state.rejected), (4, 0));
    assert!(store.query(secondary).await.unwrap().items.is_empty());
    assert_eq!(
        store.query(replacement.clone()).await.unwrap().items.len(),
        1
    );

    let keys = ResolveMappingUnits {
        expected_fingerprint: None,
        unit_keys: ["a://item/1", "a://item/2", "c://item/1", "e://item/1"]
            .map(|key| format!("fixture.{key}"))
            .into(),
    };
    let before = store.resolve_units(keys.clone()).await.unwrap();
    assert!(before.units.iter().all(|unit| unit.claim_ids.len() == 1));
    store
        .delete_source(TargetMappingSource {
            expected_fingerprint: state.fingerprint,
            id: source,
        })
        .await
        .unwrap();
    assert_eq!(store.query(mapping_query()).await.unwrap().items, local);
    assert!(store.query(replacement).await.unwrap().items.is_empty());
    let removed = store.resolve_units(keys.clone()).await.unwrap();
    assert!(
        removed.units[..3]
            .iter()
            .all(|unit| unit.claim_ids.is_empty())
    );
    assert_eq!(removed.units[3], before.units[3]);

    let restored = add_git_source(&store, &repository.remote).await;
    now += time::Duration::seconds(61);
    updates.poll_due(now).await.unwrap();
    let page = store
        .query(QueryMappings {
            source: Some(restored.clone()),
            ..mapping_query()
        })
        .await
        .unwrap();
    assert_eq!(page.items.len(), 3);
    assert!(
        page.items
            .iter()
            .all(|row| row.sources == std::slice::from_ref(&restored))
    );
    let after = store.resolve_units(keys).await.unwrap();
    assert_eq!(after.units, before.units);
    assert_eq!(after.diagnostics, before.diagnostics);
    database.shutdown().await.unwrap();
}

#[tokio::test]
#[ignore = "real million-record Git/database workload; run explicitly"]
async fn large_corpus_remains_searchable_and_editable_after_reopening() {
    let count = std::env::var("TRAKKIN_APP_TEST_SCALE_RECORDS")
        .ok()
        .map(|value| value.parse::<usize>().unwrap())
        .unwrap_or(1_000_000);
    assert!(count >= 100);
    let parent = std::env::var_os("TRAKKIN_APP_TEST_SCALE_DIRECTORY")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/corpus-scale"));
    std::fs::create_dir_all(&parent).unwrap();
    let mut directory = tempdir_in(parent).unwrap();
    if std::env::var_os("TRAKKIN_APP_TEST_SCALE_KEEP").is_some() {
        directory.disable_cleanup(true);
        println!("retained scale fixture: {}", directory.path().display());
    }
    let database = mappings::isolated_database(directory.path()).await;
    let root = directory.path().join("mappings");
    let store = MappingStore::open(database.pool(), &root).await.unwrap();
    let remote = tempfile::tempdir().unwrap();
    let repository = GitServer::open(remote.path()).await;
    let mut corpus_bytes = 0;
    let started = Instant::now();
    let records = (0..count).map(|index| {
        let record = record(index);
        corpus_bytes += record.format().len() as u64;
        record
    });
    repository.commit_records(records).await;
    let source = add_git_source(&store, &repository.remote).await;
    let generation = started.elapsed().as_secs_f64();
    let tree = Command::new("git")
        .arg("--git-dir")
        .arg(&repository.source)
        .args(["ls-tree", "-r", "--name-only", "HEAD"])
        .output()
        .await
        .unwrap();
    let physical_files = String::from_utf8(tree.stdout).unwrap().lines().count();
    println!("importing {count} records ({corpus_bytes} authored bytes)");
    let baseline_rss = rss_kib();
    let started = Instant::now();
    let store = Arc::new(store);
    let importing = store.clone();
    let task = tokio::spawn(async move {
        MappingUpdates::new(importing.clone())
            .poll_due(time::OffsetDateTime::now_utc() + time::Duration::seconds(1))
            .await
            .unwrap();
        importing.state().await
    });
    let mut read_samples = 0usize;
    let mut max_read_ms = 0.0_f64;
    let mut git_peak_rss = 0_u64;
    while !task.is_finished() {
        let read = Instant::now();
        let snapshot = store.state().await.unwrap();
        assert!(
            snapshot.records == 0 || snapshot.records == count as u64,
            "partial publication became visible"
        );
        max_read_ms = max_read_ms.max(read.elapsed().as_secs_f64() * 1000.0);
        read_samples += 1;
        git_peak_rss = git_peak_rss.max(child_git_rss_kib());
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let state = task.await.unwrap().unwrap();
    let ingest = started.elapsed().as_secs_f64();
    let git_bytes = repository.service.response_bytes.load(Ordering::Relaxed);
    let git_micros = repository.service.git_micros.load(Ordering::Relaxed);
    assert_eq!(state.records, count as u64);
    assert_eq!(state.active, count as u64);
    assert_eq!(
        mapping_source(&store, &source).await.cached_records,
        count as u64
    );
    drop(store);
    let before_open = rss_kib();
    let started = Instant::now();
    let store = MappingStore::open(database.pool(), &root).await.unwrap();
    let reopen = started.elapsed().as_secs_f64() * 1000.0;
    let after_open = rss_kib();
    assert_eq!(store.state().await.unwrap().records, count as u64);
    let started = Instant::now();
    let first = store.query(mapping_query()).await.unwrap();
    let first_page = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(first.items.len(), 50);
    assert!(first.items.iter().all(|row| row.catalog_items.is_empty()));
    let middle = count / 2;
    let mut search = mapping_query();
    search.search = Some(reference("right", middle));
    let started = Instant::now();
    let found = store.query(search).await.unwrap();
    let search_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(found.items.len(), 1);
    let expected = claim_id(&record(middle).canonical_statement());
    assert_eq!(found.items[0].claim_id, expected);
    let mut endpoint = mapping_query();
    endpoint.endpoint = Some(reference("left", middle));
    let started = Instant::now();
    assert_eq!(store.query(endpoint).await.unwrap().items, found.items);
    let endpoint_ms = started.elapsed().as_secs_f64() * 1000.0;
    let mut catalog = mapping_query();
    catalog.catalog_only = true;
    let started = Instant::now();
    assert!(store.query(catalog).await.unwrap().items.is_empty());
    let catalog_ms = started.elapsed().as_secs_f64() * 1000.0;
    let started = Instant::now();
    let result = store
        .resolve_units(ResolveMappingUnits {
            expected_fingerprint: None,
            unit_keys: vec![reference("left", middle)],
        })
        .await
        .unwrap();
    let resolve_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(result.units[0].claim_ids.len(), 1);
    assert_eq!(result.units[0].claim_ids[0], expected);
    assert!(result.diagnostics.is_empty());
    let batch = (0..count.min(1000))
        .map(|n| reference("left", n))
        .collect::<Vec<_>>();
    let started = Instant::now();
    let resolved = store.resolve_content(&batch).await.unwrap();
    let batch_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(resolved.meanings.len(), batch.len());
    let started = Instant::now();
    let mut page = mapping_query();
    page.limit = 1000;
    let mut visited = 0usize;
    let mut pages = 0;
    loop {
        let result = store.query(page.clone()).await.unwrap();
        visited += result.items.len();
        pages += 1;
        if result.next_cursor.is_none() {
            break;
        }
        page.cursor = result.next_cursor;
    }
    assert_eq!(visited, count);
    let browse = started.elapsed().as_secs_f64();
    let started = Instant::now();
    let edited = store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: format!(
                "# note An incremental edit\n{}",
                record(middle).canonical_statement()
            ),
            replaces: None,
        })
        .await
        .unwrap();
    let edit_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(edited.records, count as u64);
    let notes = store
        .query(QueryMappings {
            search: Some("An incremental edit".into()),
            ..mapping_query()
        })
        .await
        .unwrap();
    assert_eq!(notes.items.len(), 1);
    assert_eq!(notes.items[0].claim_id, expected);
    assert_eq!(notes.items[0].selected_source, LOCAL_SOURCE);
    let long = format!("scale.long://id/{}", "x".repeat(4000));
    store
        .save(SaveMapping {
            expected_fingerprint: edited.fingerprint,
            record: format!("{long} <=> scale.right://long"),
            replaces: None,
        })
        .await
        .unwrap();
    let mut long_query = mapping_query();
    long_query.endpoint = Some(long);
    assert_eq!(store.query(long_query).await.unwrap().items.len(), 1);
    let database_bytes = postgres_bytes(&database.pool()).await;
    let report = json!({
        "records": count,
        "authored_bytes": corpus_bytes,
        "physical_files": physical_files,
        "git_generation_seconds": generation,
        "git_response_bytes": git_bytes,
        "git_server_micros": git_micros,
        "import_seconds": ingest,
        "store_reopen_ms": reopen,
        "first_page_ms": first_page,
        "rare_search_ms": search_ms,
        "endpoint_ms": endpoint_ms,
        "empty_catalog_filter_ms": catalog_ms,
        "one_relation_resolution_ms": resolve_ms,
        "batch_resolution_ms": batch_ms,
        "all_records_browse_seconds": browse,
        "pages": pages,
        "single_record_edit_ms": edit_ms,
        "read_samples_during_import": read_samples,
        "max_state_read_during_import_ms": max_read_ms,
        "baseline_rss_kib": baseline_rss,
        "before_reopen_rss_kib": before_open,
        "after_reopen_rss_kib": after_open,
        "git_children_peak_rss_kib": git_peak_rss,
        "peak_rss_kib": peak_rss_kib(),
        "database_bytes": database_bytes,
        "wal_bytes": wal_bytes(directory.path()),
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    if let Ok(path) = std::env::var("TRAKKIN_APP_TEST_SCALE_REPORT") {
        std::fs::write(path, serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    database.shutdown().await.unwrap();
    assert!(
        reopen < 2000.0,
        "reopening must not rebuild the authored corpus: {reopen}ms"
    );
    assert!(
        after_open.saturating_sub(before_open) < 64 * 1024,
        "reopening loaded corpus-sized memory"
    );
}

#[tokio::test]
async fn merging_and_splitting_mappings_agrees_with_a_fresh_lookup() {
    let directory = prepared_directory().await;
    let db = mappings::isolated_database(directory.path()).await;
    let root = directory.path().join("mappings");
    let store = MappingStore::open(db.pool(), &root).await.unwrap();
    let command = || ResolveMappingUnits {
        expected_fingerprint: None,
        unit_keys: ["a://1", "b://2", "c://3", "d://4", "e://5"]
            .map(str::to_owned)
            .into(),
    };
    let bridge = "b://2 <=> c://3";
    let unrelated = "e://5 <=> f://6";
    for (record, connected) in [
        (Some(unrelated), 0),
        (Some("a://1 <=> b://2"), 1),
        (Some("c://3 <=> d://4"), 1),
        (Some(bridge), 3),
        (None, 1),
    ] {
        let fingerprint = store.state().await.unwrap().fingerprint;
        if let Some(record) = record {
            store
                .save(SaveMapping {
                    expected_fingerprint: fingerprint,
                    record: record.into(),
                    replaces: None,
                })
                .await
                .unwrap();
        } else {
            store
                .delete(TargetMapping {
                    expected_fingerprint: fingerprint,
                    claim_id: claim_id(bridge),
                })
                .await
                .unwrap();
        }
        let incremental = store.resolve_units(command()).await.unwrap();
        let cold = MappingStore::open(db.pool(), &root)
            .await
            .unwrap()
            .resolve_units(command())
            .await
            .unwrap();
        assert_eq!(incremental, cold);
        assert_eq!(incremental.units[4].claim_ids, [claim_id(unrelated)]);
        let content = store.resolve_content(&["a://1".into()]).await.unwrap();
        assert_eq!(content.meanings.len(), connected);
    }
    db.shutdown().await.unwrap();
}

#[tokio::test]
#[ignore = "large connected component and 100,001 unrelated roots"]
async fn isolate_an_oversized_component_without_losing_unrelated_roots() {
    let directory = prepared_directory().await;
    let db = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(db.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    let remote = tempfile::tempdir().unwrap();
    let repository = GitServer::open(remote.path()).await;
    repository
        .commit_records(
            (0..100_001)
                .map(|n| {
                    parse(&format!("a://hub <=> b://{n}"))
                        .unwrap()
                        .into_records()
                        .pop()
                        .unwrap()
                })
                .chain([record(1)]),
        )
        .await;
    add_git_source(&store, &repository.remote).await;
    MappingUpdates::new(store.clone())
        .poll_due(time::OffsetDateTime::now_utc() + time::Duration::SECOND)
        .await
        .unwrap();
    let state = store.state().await.unwrap();
    assert_eq!(state.records, 100_002);
    let isolated = (0..100_001)
        .map(|n| format!("orphan://{n}"))
        .collect::<Vec<_>>();
    let start = Instant::now();
    let empty = store.resolve_content(&isolated).await.unwrap();
    assert!(empty.unavailable.is_empty() && empty.meanings.is_empty());
    let sparse_time = start.elapsed();
    let start = Instant::now();
    let mixed = store
        .resolve_content(&["a://hub".into(), reference("left", 1)])
        .await
        .unwrap();
    println!(
        "100001 isolated: {sparse_time:?}; oversized plus independent: {:?}",
        start.elapsed()
    );
    assert_eq!(mixed.unavailable, ["a://hub".to_owned()].into());
    assert_eq!(mixed.meanings.len(), 1);
    assert_eq!(mixed.diagnostics.len(), 1);
    db.shutdown().await.unwrap();
}

#[tokio::test]
#[ignore = "requires TRAKKIN_APP_TEST_CORPUS; run explicitly"]
async fn real_corpus_cold_start() {
    let corpus = std::env::var("TRAKKIN_APP_TEST_CORPUS").expect("TRAKKIN_APP_TEST_CORPUS");
    let branch = std::env::var("TRAKKIN_APP_TEST_CORPUS_BRANCH").unwrap_or_else(|_| "main".into());
    let remote = tempfile::tempdir().unwrap();
    let served = remote.path().join("community");
    let clone = Command::new("git")
        .args(["clone", "--bare", "--quiet", "--branch", &branch, &corpus])
        .arg(&served)
        .status()
        .await
        .unwrap();
    assert!(clone.success());
    let server = GitServer::serve(remote.path(), served.clone()).await;
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let root = directory.path().join("mappings");
    let store = Arc::new(MappingStore::open(database.pool(), &root).await.unwrap());
    store
        .save_source(SaveMappingSource {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            id: None,
            display_name: "Real corpus".into(),
            url: server.remote.clone(),
            branch: branch.clone(),
            interval_minutes: Some(1),
            enabled: true,
        })
        .await
        .unwrap();
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    let started = Instant::now();
    MappingUpdates::new(store.clone())
        .poll_due(now)
        .await
        .unwrap();
    let first_import = started.elapsed().as_secs_f64();
    let records = store.state().await.unwrap().records;
    let peak_after_first = peak_rss_kib();
    let downloaded = server.service.response_bytes.load(Ordering::Relaxed);
    let initial_database = postgres_bytes(&database.pool()).await;
    let initial_wal = wal_bytes(directory.path());
    println!("Imported {records} mappings in {first_import:.1}s, {initial_database} in PostgreSQL");
    drop(store);

    let published = tokio::task::spawn_blocking({
        let served = served.clone();
        let branch = format!("refs/heads/{branch}");
        move || {
            let git = GitRepository::open(&served).unwrap();
            let mut corpus = Corpus::local_inferred(git, &branch).unwrap();
            let snapshot = corpus.refresh().unwrap();
            assert_eq!(snapshot.len() as u64, records);
            let Some((id, assertion)) = snapshot.assertions(None, 1).next() else {
                return snapshot.commit().clone();
            };
            let patch = Patch {
                edits: vec![Edit::Remove {
                    id: id.clone(),
                    expected: assertion.record.revision().clone(),
                }],
            };
            corpus
                .commit_local(&snapshot, &patch, Default::default(), "Remove one mapping")
                .unwrap()
                .unwrap()
        }
    })
    .await
    .unwrap();
    let restarted = Arc::new(MappingStore::open(database.pool(), &root).await.unwrap());
    let started = Instant::now();
    MappingUpdates::new(restarted.clone())
        .poll_due(now + time::Duration::seconds(61))
        .await
        .unwrap();
    let restart_update = started.elapsed().as_secs_f64();
    let sources = restarted.sources().await.unwrap();
    let source = sources.sources.iter().find(|s| s.url.is_some()).unwrap();
    assert_eq!(source.revision.as_deref(), Some(published.as_str()));
    assert_eq!(
        restarted.state().await.unwrap().records,
        records.saturating_sub(1)
    );
    let report = json!({
        "records": records,
        "database_bytes": initial_database,
        "wal_bytes": initial_wal,
        "updated_wal_bytes": wal_bytes(directory.path()),
        "initial_git_bytes": downloaded,
        "update_git_bytes": server.service.response_bytes.load(Ordering::Relaxed) - downloaded,
        "updated_database_bytes": postgres_bytes(&database.pool()).await,
        "first_import_seconds": first_import,
        "restart_update_seconds": restart_update,
        "peak_rss_kib_after_first_import": peak_after_first,
        "peak_rss_kib": peak_rss_kib(),
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    database.shutdown().await.unwrap();
}
