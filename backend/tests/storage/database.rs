#![cfg(feature = "embedded-database")]

#[path = "../support/catalog.rs"]
mod catalog;
#[path = "../support/mappings.rs"]
mod mappings;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use mappings::{add_git_source, mapping_query, mapping_source, save_local};
use tempfile::tempdir;
use trakkin::{
    models::{
        catalog::{ContentAddress, Item},
        mappings::{OrderMappingSources, QueryMappings, SaveMappingSource, TargetMappingSource},
    },
    storage::{
        catalog::CatalogStore,
        mappings::{MappingStore, MappingUpdates},
    },
};
use trakkin_fixtures::git::{GitServer, claim_id};

const ORIGINAL: &str = "example.identities://title/tt0133093 <=> example.registry://movie/603";
const CORRECTION: &str = "example.identities://title/tt0133093 <=> example.registry://movie/604";

#[tokio::test]
async fn an_invalid_file_keeps_the_last_own_mappings() {
    let directory = tempdir().unwrap();
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    save_local(&store, directory.path(), ORIGINAL).await;
    let before = store.query(mapping_query()).await.unwrap();
    assert_eq!(before.items.len(), 1);
    let broken = format!("{CORRECTION}\n\nthis is not a mapping");
    save_local(&store, directory.path(), &broken).await;
    assert_eq!(
        store.query(mapping_query()).await.unwrap().items,
        before.items
    );
    save_local(&store, directory.path(), CORRECTION).await;
    let after = store.query(mapping_query()).await.unwrap();
    assert_eq!(after.items[0].claim_id, claim_id(CORRECTION));
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn source_metadata_edits_preserve_health_and_pending_checks() {
    let directory = tempdir().unwrap();
    let remote_directory = tempdir().unwrap();
    let server = GitServer::open(remote_directory.path()).await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    let source_id = add_git_source(&store, &server.remote).await;
    sqlx::query(
        "UPDATE mapping_sources SET
    last_error = 'Remote unavailable',
    consecutive_failures = 2,
    last_checked_at = NOW(),
    last_successful_check_at = NOW(),
    check_started_at = NOW()
WHERE id = $1
",
    )
    .bind(&source_id)
    .execute(&database.pool())
    .await
    .unwrap();
    let mut expected = mapping_source(&store, &source_id).await;
    let mut command = SaveMappingSource {
        expected_fingerprint: store.state().await.unwrap().fingerprint,
        id: Some(source_id.clone()),
        display_name: "Renamed community".into(),
        url: server.remote.clone(),
        branch: "main".into(),
        interval_minutes: 1,
        enabled: true,
    };
    store.save_source(command.clone()).await.unwrap();
    expected.display_name = command.display_name.clone();
    assert_eq!(mapping_source(&store, &source_id).await, expected);
    command.expected_fingerprint = store.state().await.unwrap().fingerprint;
    command.branch = "another-branch".into();
    store.save_source(command).await.unwrap();
    let changed = mapping_source(&store, &source_id).await;
    assert!(changed.last_error.is_none());
    assert!(changed.check_started_at.is_none());
    assert!(changed.last_successful_check_at.is_none());
    assert!(changed.last_checked_at.is_none());
    assert_eq!(changed.consecutive_failures, 0);
    assert_ne!(changed.next_check_at, expected.next_check_at);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn mapping_readers_catch_up_other_instances_without_taking_the_writer_lock() {
    let directory = tempdir().unwrap();
    let database = mappings::isolated_database(directory.path()).await;
    let writer = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    save_local(&writer, directory.path(), ORIGINAL).await;
    let saved = writer.state().await.unwrap();
    let mut transaction = database.pool().begin().await.unwrap();
    sqlx::query(
        "SELECT pg_advisory_xact_lock($1)
",
    )
    .bind(0x7472616b6d617073_i64)
    .execute(&mut *transaction)
    .await
    .unwrap();
    let reader = tokio::time::timeout(
        Duration::from_secs(5),
        MappingStore::open(database.pool(), directory.path()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(reader.state().await.unwrap(), saved);
    assert_eq!(
        resolved(&reader, "example.identities://title/tt0133093").await,
        1
    );
    transaction.rollback().await.unwrap();
    for step in 0..8 {
        let record = format!("# note Updated addition {step}\n{ORIGINAL}");
        save_local(&writer, directory.path(), &record).await;
    }
    let invalidations: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mapping_invalidations
",
    )
    .fetch_one(&database.pool())
    .await
    .unwrap();
    assert_eq!(
        invalidations, 0,
        "persistent projections drain their dirty queue atomically"
    );
    let latest = writer.state().await.unwrap();
    assert_ne!(latest.fingerprint, saved.fingerprint);
    assert_eq!(reader.state().await.unwrap(), latest);
    save_local(&writer, directory.path(), "").await;
    assert_eq!(reader.state().await.unwrap().records, 0);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn mapping_checks_release_on_shutdown_and_recover_after_a_crash() {
    let directory = tempdir().unwrap();
    let remote_directory = tempdir().unwrap();
    let server = GitServer::open(remote_directory.path()).await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), directory.path())
            .await
            .unwrap(),
    );
    let source_id = add_git_source(&store, &server.remote).await;
    server.service.pause.send_replace(true);
    let (stop, shutdown) = tokio::sync::watch::channel(false);
    let worker = tokio::spawn(MappingUpdates::new(store.clone()).run(shutdown));
    server.wait_for_fetch().await;
    let in_flight = mapping_source(&store, &source_id).await;
    assert!(in_flight.check_started_at.is_some());

    stop.send_replace(true);
    tokio::time::timeout(Duration::from_secs(5), worker)
        .await
        .expect("shutdown releases the active check without waiting for Git")
        .unwrap();
    let cancelled = mapping_source(&store, &source_id).await;
    assert!(cancelled.check_started_at.is_none());
    assert_eq!(cancelled.last_checked_at, in_flight.last_checked_at);
    assert_eq!(cancelled.next_check_at, in_flight.next_check_at);
    server.service.pause.send_replace(false);

    sqlx::query(
        "UPDATE mapping_sources
SET check_started_at = NOW() - INTERVAL '16 minutes'
WHERE kind = 'git'
",
    )
    .execute(&database.pool())
    .await
    .unwrap();

    MappingUpdates::new(store.clone())
        .poll_due(time::OffsetDateTime::now_utc())
        .await
        .unwrap();
    let source = mapping_source(&store, &source_id).await;
    assert!(source.check_started_at.is_none());
    assert!(source.last_checked_at.is_some());
    assert!(source.next_check_at > source.last_checked_at);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn persistent_mapping_queries_keep_literal_search_and_cursor_scope() {
    let directory = tempdir().unwrap();
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    save_local(
        &store,
        directory.path(),
        "# note CaseNeedle 100%_literal
a://one <=> b://one

# note 1000xliteral
a://two <=> b://two

a://three <=> b://three",
    )
    .await;
    let mut request = mapping_query();
    request.source = Some("local".into());
    request.limit = 1;
    let first = store.query(request.clone()).await.unwrap();
    assert_eq!(first.items.len(), 1);
    request.cursor = first.next_cursor;
    let second = store.query(request.clone()).await.unwrap();
    assert_ne!(first.items[0].claim_id, second.items[0].claim_id);
    request.source = Some("other".into());
    assert!(store.query(request).await.is_err());
    let mut request = mapping_query();
    request.search = Some("100%_literal".into());
    let page = store.query(request).await.unwrap();
    assert_eq!(page.items.len(), 1);
    let mut request = mapping_query();
    request.search = Some("caseneedle".into());
    assert_eq!(store.query(request).await.unwrap().items.len(), 1);
    let mut request = mapping_query();
    request.endpoint = Some("a://three".into());
    let page = store.query(request).await.unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].left, "a://three");
    assert_eq!(page.items[0].right, "b://three");
    assert!(!page.items[0].in_catalog);
    let mut request = mapping_query();
    request.catalog_only = true;
    assert!(store.query(request).await.unwrap().items.is_empty());
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn catalog_membership_follows_tracked_items() {
    let (directory, database) = catalog::seeded_database().await;
    let pool = database.pool();
    let store = MappingStore::open(pool.clone(), directory.path())
        .await
        .unwrap();
    save_local(&store, directory.path(), ORIGINAL).await;
    let catalog = CatalogStore::new(pool.clone());
    let source = catalog.target(catalog::SOURCE).await.unwrap();
    let sequence = Item {
        key: "part".into(),
        title: "Sequence".into(),
        addresses: vec![ContentAddress::counter(
            "example.registry://movie/603",
            "part",
            "position",
        )],
        ..Default::default()
    };
    catalog.record(&source, &sequence).await.unwrap();
    let filtered = QueryMappings {
        catalog_only: true,
        ..mapping_query()
    };
    let result = store.query(filtered.clone()).await.unwrap().items.remove(0);
    assert!(result.in_catalog);
    sqlx::query("UPDATE catalog_items SET removed_at = CURRENT_TIMESTAMP WHERE source_id = $1")
        .bind(catalog::SOURCE)
        .execute(&pool)
        .await
        .unwrap();
    assert!(store.query(filtered).await.unwrap().items.is_empty());
    let hidden = store.query(mapping_query()).await.unwrap().items.remove(0);
    assert!(!hidden.in_catalog);
}

#[tokio::test]
async fn reopening_preserves_committed_mappings_and_search_results() {
    let directory = tempdir().unwrap();
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    save_local(&store, directory.path(), ORIGINAL).await;
    let before = store.state().await.unwrap();
    let mut request = mapping_query();
    request.endpoint = Some("example.identities://title/tt0133093".into());
    let page = store.query(request.clone()).await.unwrap();
    assert_eq!(page.items[0].claim_id, claim_id(ORIGINAL));
    drop(store);
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    assert_eq!(store.state().await.unwrap(), before);
    assert_eq!(store.query(request).await.unwrap(), page);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn authored_notes_change_browse_revision_without_invalidating_mapping_meaning() {
    let directory = tempdir().unwrap();
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    let mut states = Vec::new();
    for record in [
        &format!("# note First explanation\n{ORIGINAL}"),
        &format!("# note Clearer explanation\n{ORIGINAL}"),
        CORRECTION,
    ] {
        save_local(&store, directory.path(), record).await;
        states.push(store.state().await.unwrap());
    }
    let [first, second, changed] = states.try_into().unwrap();
    assert_ne!(first.fingerprint, second.fingerprint);
    assert_eq!(first.evaluation_revision, second.evaluation_revision);
    assert_ne!(second.evaluation_revision, changed.evaluation_revision);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn reviewed_corpus_import_retains_last_good_commit() {
    let directory = tempdir().unwrap();
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    let revision = server.commit(ORIGINAL).await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), directory.path())
            .await
            .unwrap(),
    );
    let source = add_git_source(&store, &server.remote).await;
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    let worker = MappingUpdates::new(store.clone());
    worker.poll_due(now).await.unwrap();
    assert_eq!(
        mapping_source(&store, &source).await.revision.as_deref(),
        Some(revision.as_str())
    );
    let expected = store.state().await.unwrap();
    assert_eq!(expected.records, 1);

    server
        .commit_files(BTreeMap::from([(
            "manifest.toml".into(),
            "not a corpus".into(),
        )]))
        .await;
    worker
        .poll_due(now + time::Duration::seconds(61))
        .await
        .unwrap();
    let failed = mapping_source(&store, &source).await;
    assert_eq!(failed.revision.as_deref(), Some(revision.as_str()));
    assert_eq!(failed.consecutive_failures, 1);
    assert_eq!(store.state().await.unwrap(), expected);

    let updated = server
        .commit(&format!("{ORIGINAL}\n\narchive.private://collection/17 :: entry(order=published, entry=4..6) => tracker.private://work/9 :: step(step=1..3)"))
        .await;
    worker
        .poll_due(now + time::Duration::seconds(250))
        .await
        .unwrap();
    let refreshed = mapping_source(&store, &source).await;
    assert_eq!(refreshed.revision.as_deref(), Some(updated.as_str()));
    assert_eq!(refreshed.consecutive_failures, 0);
    assert_eq!(resolved(&store, "archive.private://collection/17").await, 1);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn lost_cache_can_fast_forward_but_rewritten_history_requires_an_explicit_reset() {
    let directory = tempdir().unwrap();
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    let original = server.commit(ORIGINAL).await;
    let db = mappings::isolated_database(directory.path()).await;
    let cache = directory.path().join("mapping-repositories");
    let store = Arc::new(
        MappingStore::open(db.pool(), directory.path())
            .await
            .unwrap(),
    );
    let source = add_git_source(&store, &server.remote).await;
    let worker = MappingUpdates::new(store.clone());
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(2);
    worker.poll_due(now).await.unwrap();
    let initial = store.state().await.unwrap();
    let installed = mapping_source(&store, &source).await;
    assert_eq!(installed.revision.as_deref(), Some(original.as_str()));
    worker
        .poll_due(now + time::Duration::seconds(70))
        .await
        .unwrap();
    assert_eq!(store.state().await.unwrap(), initial);
    tokio::fs::remove_dir_all(cache.join(&source))
        .await
        .unwrap();
    let forward = server.commit(CORRECTION).await;
    worker
        .poll_due(now + time::Duration::seconds(140))
        .await
        .unwrap();
    assert_eq!(
        mapping_source(&store, &source).await.revision.as_deref(),
        Some(forward.as_str())
    );
    let accepted = store.query(mapping_query()).await.unwrap();
    assert_eq!(accepted.items[0].claim_id, claim_id(CORRECTION));
    let rewind = tokio::process::Command::new("git")
        .arg("--git-dir")
        .arg(&server.source)
        .args(["update-ref", "refs/heads/main", &original, &forward])
        .status()
        .await
        .unwrap();
    assert!(rewind.success());
    for (elapsed, clear) in [(210, false), (600, true)] {
        if clear {
            tokio::fs::remove_dir_all(cache.join(&source))
                .await
                .unwrap();
        }
        worker
            .poll_due(now + time::Duration::seconds(elapsed))
            .await
            .unwrap();
        let rejected = mapping_source(&store, &source).await;
        assert_eq!(rejected.revision.as_deref(), Some(forward.as_str()));
        assert!(
            rejected
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("remove and re-add")),
            "{:?}",
            rejected.last_error
        );
        assert_eq!(store.query(mapping_query()).await.unwrap(), accepted);
    }
    store
        .delete_source(TargetMappingSource {
            expected_fingerprint: store.sources().await.unwrap().fingerprint,
            id: source,
        })
        .await
        .unwrap();
    let source = add_git_source(&store, &server.remote).await;
    worker
        .poll_due(now + time::Duration::seconds(900))
        .await
        .unwrap();
    assert_eq!(
        mapping_source(&store, &source).await.revision.as_deref(),
        Some(original.as_str())
    );
    let reset = store.state().await.unwrap();
    assert_eq!(reset.records, initial.records);
    assert_eq!(resolved(&store, "example.registry://movie/603").await, 1);
    assert_eq!(resolved(&store, "example.registry://movie/604").await, 0);
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn approved_denials_use_source_precedence_in_both_directions() {
    let directory = tempdir().unwrap();
    let (approving, denying) = (tempdir().unwrap(), tempdir().unwrap());
    let approving = GitServer::open(approving.path()).await;
    let denying = GitServer::open(denying.path()).await;
    approving.commit("a://1 <=> b://1").await;
    denying.commit("# Different works\nb://1 !<=> a://1").await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), directory.path())
            .await
            .unwrap(),
    );
    let denied = add_git_source(&store, &denying.remote).await;
    let approved = add_git_source(&store, &approving.remote).await;
    MappingUpdates::new(store.clone())
        .poll_due(time::OffsetDateTime::now_utc() + time::Duration::seconds(1))
        .await
        .unwrap();
    let before = store.state().await.unwrap();
    assert_eq!(before.records, 2);
    assert_eq!(resolved(&store, "a://1").await, 0);
    assert_eq!(resolved(&store, "b://1").await, 0);
    let after = store
        .order_sources(OrderMappingSources {
            expected_fingerprint: before.fingerprint,
            source_ids: vec![approved.clone(), denied],
        })
        .await
        .unwrap();
    assert_eq!(resolved(&store, "a://1").await, 1);
    assert_eq!(resolved(&store, "b://1").await, 1);
    let removed = store
        .delete_source(TargetMappingSource {
            expected_fingerprint: after.fingerprint,
            id: approved,
        })
        .await
        .unwrap();
    assert_eq!(removed.records, 1);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn imports_after_a_restart_match_a_fresh_catalog_with_own_mappings() {
    let directory = tempdir().unwrap();
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    server
        .commit("a://1 <=> b://1\n\na://2 <=> b://2\n\n# Kept note\na://4 <=> b://4")
        .await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), directory.path())
            .await
            .unwrap(),
    );
    let source = add_git_source(&store, &server.remote).await;
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    MappingUpdates::new(store.clone())
        .poll_due(now)
        .await
        .unwrap();
    let by_source = QueryMappings {
        source: Some(source.clone()),
        ..mapping_query()
    };
    let before = store.query(by_source.clone()).await.unwrap();
    assert_eq!(before.items.len(), 3);
    assert!(
        before
            .items
            .iter()
            .any(|row| row.metadata.iter().any(|note| note.contains("Kept note")))
    );

    let own = "# Different works\na://1 !<=> b://1\n\na://1 <=> b://5";
    save_local(&store, directory.path(), own).await;
    drop(store);

    let updated = server
        .commit("a://1 <=> b://1\n\na://3 <=> b://3\n\n# Changed note\na://4 <=> b://4")
        .await;
    let restarted = Arc::new(
        MappingStore::open(database.pool(), directory.path())
            .await
            .unwrap(),
    );
    MappingUpdates::new(restarted.clone())
        .poll_due(now + time::Duration::seconds(61))
        .await
        .unwrap();
    let after = restarted.query(by_source).await.unwrap();
    assert_eq!(after.items.len(), 3);
    assert!(
        after
            .items
            .iter()
            .any(|row| row.canonical_statement == "a://3 <=> b://3")
    );
    assert!(after.items.iter().any(|row| {
        row.canonical_statement == "a://4 <=> b://4"
            && row
                .metadata
                .iter()
                .any(|note| note.contains("Changed note"))
    }));
    let installed = mapping_source(&restarted, &source).await;
    assert_eq!(installed.revision, Some(updated));
    assert_eq!(installed.cached_records, 3);

    let clean = tempdir().unwrap();
    let cold = mappings::isolated_database(clean.path()).await;
    let rebuilt = Arc::new(MappingStore::open(cold.pool(), clean.path()).await.unwrap());
    add_git_source(&rebuilt, &server.remote).await;
    MappingUpdates::new(rebuilt.clone())
        .poll_due(time::OffsetDateTime::now_utc() + time::Duration::SECOND)
        .await
        .unwrap();
    save_local(&rebuilt, clean.path(), own).await;
    let roots = (1..=5)
        .flat_map(|id| [format!("a://{id}"), format!("b://{id}")])
        .collect::<Vec<_>>();
    let incremental = restarted.resolve_content(&roots).await.unwrap();
    let full = rebuilt.resolve_content(&roots).await.unwrap();
    assert_eq!(incremental.meanings, full.meanings);
    assert_eq!(incremental.diagnostics, full.diagnostics);
    assert_eq!(resolved(&restarted, "b://5").await, 1);
    assert_eq!(incremental.denials, full.denials);
    assert_eq!(incremental.denials.len(), 1);
    assert_eq!(restarted.state().await.unwrap().records, 5);
    cold.shutdown().await.unwrap();
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn bundled_collections_follow_v1_and_can_move_to_other_repositories() {
    let directory = tempdir().unwrap();
    let database = trakkin::storage::database::DatabaseRuntime::start(directory.path())
        .await
        .unwrap();
    let store = Arc::new(
        MappingStore::open(database.pool(), directory.path())
            .await
            .unwrap(),
    );
    let sources = store.sources().await.unwrap().sources;
    assert_eq!(sources.len(), 2);
    let video = GitServer::open(&directory.path().join("video")).await;
    let print = GitServer::open(&directory.path().join("print")).await;
    let mut revisions = Vec::new();
    for (source, (name, collection, statement)) in sources.iter().zip([
        ("video", &video, "a://1 <=> b://1"),
        ("print", &print, "c://2 <=> d://2"),
    ]) {
        let url = format!("https://github.com/trakkin/trakkin-mappings-{name}.git");
        assert_eq!(source.url, url);
        assert_eq!(source.branch, "v1");
        revisions.push(collection.commit(statement).await);
        store
            .save_source(SaveMappingSource {
                expected_fingerprint: store.state().await.unwrap().fingerprint,
                id: Some(source.id.clone()),
                display_name: source.display_name.clone(),
                url: collection.remote.clone(),
                branch: "main".into(),
                interval_minutes: 1,
                enabled: true,
            })
            .await
            .unwrap();
    }
    let updates = MappingUpdates::new(store.clone());
    updates
        .poll_due(time::OffsetDateTime::now_utc() + time::Duration::seconds(1))
        .await
        .unwrap();
    let installed = store.sources().await.unwrap().sources;
    for (source, revision) in installed.iter().zip(&revisions) {
        assert_eq!(
            source.revision.as_ref(),
            Some(revision),
            "{:?}",
            source.last_error
        );
        assert_eq!(source.cached_records, 1);
    }
    store
        .delete_source(TargetMappingSource {
            id: sources[0].id.clone(),
            expected_fingerprint: store.state().await.unwrap().fingerprint,
        })
        .await
        .unwrap();
    let page = store.query(mapping_query()).await.unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].canonical_statement, "c://2 <=> d://2");
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn moving_a_source_to_another_repository_replaces_its_mappings() {
    let directory = tempdir().unwrap();
    let (first_remote, second_remote) = (tempdir().unwrap(), tempdir().unwrap());
    let first = GitServer::open(first_remote.path()).await;
    let second = GitServer::open(second_remote.path()).await;
    first.commit("a://1 <=> b://1").await;
    let moved_revision = second.commit("c://1 <=> d://1").await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), directory.path())
            .await
            .unwrap(),
    );
    let source = add_git_source(&store, &first.remote).await;
    let updates = MappingUpdates::new(store.clone());
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    updates.poll_due(now).await.unwrap();
    let before = store.state().await.unwrap();
    assert_eq!(before.records, 1);
    let pending = store
        .save_source(SaveMappingSource {
            expected_fingerprint: before.fingerprint,
            id: Some(source.clone()),
            display_name: "Reviewed corpus".into(),
            url: second.remote.clone(),
            branch: "main".into(),
            interval_minutes: 1,
            enabled: true,
        })
        .await
        .unwrap();
    assert_ne!(pending.evaluation_revision, before.evaluation_revision);
    assert_eq!(pending.records, 0);
    assert!(store.query(mapping_query()).await.unwrap().items.is_empty());
    let awaiting = mapping_source(&store, &source).await;
    assert_eq!(awaiting.cached_records, 0);
    assert!(awaiting.last_updated_at.is_none());
    updates
        .poll_due(now + time::Duration::seconds(1))
        .await
        .unwrap();
    let moved = mapping_source(&store, &source).await;
    assert_eq!(moved.cached_records, 1);
    assert_eq!(moved.revision.as_deref(), Some(moved_revision.as_str()));
    assert_eq!(moved.consecutive_failures, 0);
    let page = store.query(mapping_query()).await.unwrap();
    let statements = page
        .items
        .iter()
        .map(|item| item.canonical_statement.as_str())
        .collect::<Vec<_>>();
    assert_eq!(statements, ["c://1 <=> d://1"]);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn moving_a_mapping_between_shards_preserves_its_meaning() {
    let directory = tempdir().unwrap();
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    let manifest = "version = 1\ninstance = \"fixture\"\nlicenses = [\"CC0-1.0\"]\n[namespaces]\na = {}\nb = {}\n";
    let record = "a://1 <=> b://1\n";
    let claim = claim_id(record);
    let radix = &claim["v1:".len()..][..1];
    let publish = |shard: String| {
        BTreeMap::from([
            ("manifest.toml".to_owned(), manifest.to_owned()),
            (shard, record.to_owned()),
        ])
    };
    server
        .commit_files(publish("mappings/a+b/12/3.trk".into()))
        .await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), directory.path())
            .await
            .unwrap(),
    );
    let source = add_git_source(&store, &server.remote).await;
    let updates = MappingUpdates::new(store.clone());
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    updates.poll_due(now).await.unwrap();
    let before = store.query(mapping_query()).await.unwrap();
    assert_eq!(before.items[0].claim_id, claim);
    let revision = store.state().await.unwrap().evaluation_revision;
    let relocated = server
        .commit_files(publish(format!("mappings/a+b/12/3{radix}.trk")))
        .await;
    updates
        .poll_due(now + time::Duration::seconds(61))
        .await
        .unwrap();
    assert_eq!(
        mapping_source(&store, &source).await.revision,
        Some(relocated)
    );
    assert_eq!(store.state().await.unwrap().evaluation_revision, revision);
    assert_eq!(
        store.query(mapping_query()).await.unwrap().items,
        before.items
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_new_evaluator_rebuilds_stored_mappings_when_the_catalog_opens() {
    let directory = tempdir().unwrap();
    let database = mappings::isolated_database(directory.path()).await;
    let pool = database.pool();
    let store = MappingStore::open(pool.clone(), directory.path())
        .await
        .unwrap();
    save_local(&store, directory.path(), "a://1 <=> b://2").await;
    let expected = store.resolve_content(&["a://1".into()]).await.unwrap();
    drop(store);
    sqlx::raw_sql(
        r#"
UPDATE mapping_evaluation SET evaluator = 0;
UPDATE mapping_origins SET semantic_revision = 'obsolete';
DELETE FROM mapping_endpoints;
"#,
    )
    .execute(&pool)
    .await
    .unwrap();

    let store = MappingStore::open(pool, directory.path()).await.unwrap();
    let resolved = store.resolve_content(&["a://1".into()]).await.unwrap();
    assert_eq!(resolved.revision, expected.revision);
    assert_eq!(resolved.meanings.len(), 1);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn invalid_stored_records_quarantine_only_their_component() {
    let directory = tempdir().unwrap();
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    save_local(
        &store,
        directory.path(),
        "a://1 <=> b://1\n\na://1 <=> c://1\n\nd://1 <=> e://1",
    )
    .await;
    let broken = claim_id("a://1 <=> c://1");
    sqlx::query(
        "UPDATE mapping_origins
SET canonical_record = 'not a mapping'
WHERE claim_id = $1
",
    )
    .bind(&broken)
    .execute(&database.pool())
    .await
    .unwrap();
    let resolved = store
        .resolve_content(&["a://1".into(), "d://1".into()])
        .await
        .unwrap();
    assert_eq!(resolved.meanings.len(), 1);
    assert_eq!(resolved.meanings[0].left[0].domain.root().as_str(), "d://1");
    assert_eq!(resolved.diagnostics.len(), 1);
    assert!(resolved.diagnostics[0].contains("a://1"));
    database.shutdown().await.unwrap();
}

async fn resolved(store: &MappingStore, reference: &str) -> usize {
    let mappings = store.resolve_content(&[reference.into()]).await.unwrap();
    mappings.meanings.len()
}
