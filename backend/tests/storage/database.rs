#![cfg(feature = "embedded-database")]

#[path = "../support/mappings.rs"]
mod mappings;

use std::{collections::BTreeMap, time::Duration};

use mappings::{add_git_source, save_local};
use tempfile::tempdir;
use trakkin::storage::{database::DatabaseRuntime, mappings::MappingStore};
use trakkin_fixtures::git::{GitServer, claim_id};

const ORIGINAL: &str = "example.identities://title/tt0133093 <=> example.registry://movie/603";
const CORRECTION: &str = "example.identities://title/tt0133093 <=> example.registry://movie/604";

#[tokio::test]
async fn an_invalid_file_keeps_the_last_own_mappings() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    save_local(&store, directory.path(), ORIGINAL).await;
    let original = "example.registry://movie/603";
    let correction = "example.registry://movie/604";
    assert_eq!(resolved(&store, original).await, 1);
    let broken = format!("{CORRECTION}\n\nthis is not a mapping");
    save_local(&store, directory.path(), &broken).await;
    assert_eq!(resolved(&store, original).await, 1);
    assert_eq!(resolved(&store, correction).await, 0);
    save_local(&store, directory.path(), CORRECTION).await;
    assert_eq!(resolved(&store, original).await, 0);
    assert_eq!(resolved(&store, correction).await, 1);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn mapping_readers_catch_up_other_instances_without_taking_the_writer_lock() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let writer = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    save_local(&writer, directory.path(), ORIGINAL).await;
    let saved = revision(&writer).await;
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
    assert_eq!(revision(&reader).await, saved);
    assert_eq!(
        resolved(&reader, "example.identities://title/tt0133093").await,
        1
    );
    transaction.rollback().await.unwrap();
    for step in 0..8 {
        let record = format!("{ORIGINAL}\n\na://{step} <=> b://{step}");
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
    let latest = revision(&writer).await;
    assert_ne!(latest, saved);
    assert_eq!(revision(&reader).await, latest);
    save_local(&writer, directory.path(), "").await;
    assert_eq!(
        resolved(&reader, "example.identities://title/tt0133093").await,
        0
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn reopening_preserves_committed_mappings() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    save_local(&store, directory.path(), ORIGINAL).await;
    let roots = ["example.identities://title/tt0133093".into()];
    let before = store.resolve_content(&roots).await.unwrap();
    assert_eq!(before.meanings.len(), 1);
    drop(store);
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    let after = store.resolve_content(&roots).await.unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.meanings, before.meanings);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn authored_notes_do_not_invalidate_mapping_meaning() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    let mut revisions = Vec::new();
    for record in [
        &format!("# note First explanation\n{ORIGINAL}"),
        &format!("# note Clearer explanation\n{ORIGINAL}"),
        CORRECTION,
    ] {
        save_local(&store, directory.path(), record).await;
        revisions.push(revision(&store).await);
    }
    let [first, second, changed] = revisions.try_into().unwrap();
    assert_eq!(first, second);
    assert_ne!(second, changed);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn reviewed_corpus_import_retains_last_good_commit() {
    let directory = tempdir().unwrap();
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    let revision = server.commit(ORIGINAL).await;
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    let source = add_git_source(&store, &server.remote).await;
    store.check_next().await.unwrap();
    assert_eq!(
        store.source(&source).await.unwrap().revision.as_deref(),
        Some(revision.as_str())
    );
    let expected = self::revision(&store).await;
    assert_eq!(resolved(&store, "example.registry://movie/603").await, 1);

    server
        .commit_files(BTreeMap::from([(
            "manifest.toml".into(),
            "not a corpus".into(),
        )]))
        .await;
    check(&store, &source).await;
    let failed = store.source(&source).await.unwrap();
    assert_eq!(failed.revision.as_deref(), Some(revision.as_str()));
    assert!(failed.error.is_some());
    assert_eq!(self::revision(&store).await, expected);

    let updated = server
        .commit(&format!("{ORIGINAL}\n\narchive.private://collection/17 :: entry(order=published, entry=4..6) => tracker.private://work/9 :: step(step=1..3)"))
        .await;
    check(&store, &source).await;
    let refreshed = store.source(&source).await.unwrap();
    assert_eq!(refreshed.revision.as_deref(), Some(updated.as_str()));
    assert!(refreshed.error.is_none());
    assert_eq!(resolved(&store, "archive.private://collection/17").await, 1);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn lost_cache_can_fast_forward_but_rewritten_history_requires_an_explicit_reset() {
    let directory = tempdir().unwrap();
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    let original = server.commit(ORIGINAL).await;
    let db = DatabaseRuntime::start(directory.path()).await.unwrap();
    let cache = directory.path().join("mapping-repositories");
    let store = MappingStore::open(db.pool(), directory.path())
        .await
        .unwrap();
    let source = add_git_source(&store, &server.remote).await;
    store.check_next().await.unwrap();
    let initial = revision(&store).await;
    let installed = store.source(&source).await.unwrap();
    assert_eq!(installed.revision.as_deref(), Some(original.as_str()));
    check(&store, &source).await;
    assert_eq!(revision(&store).await, initial);
    tokio::fs::remove_dir_all(cache.join(&source))
        .await
        .unwrap();
    let forward = server.commit(CORRECTION).await;
    check(&store, &source).await;
    assert_eq!(
        store.source(&source).await.unwrap().revision.as_deref(),
        Some(forward.as_str())
    );
    let accepted = revision(&store).await;
    assert_eq!(resolved(&store, "example.registry://movie/604").await, 1);
    let rewind = tokio::process::Command::new("git")
        .arg("--git-dir")
        .arg(&server.source)
        .args(["update-ref", "refs/heads/main", &original, &forward])
        .status()
        .await
        .unwrap();
    assert!(rewind.success());
    for clear in [false, true] {
        if clear {
            tokio::fs::remove_dir_all(cache.join(&source))
                .await
                .unwrap();
        }
        check(&store, &source).await;
        let rejected = store.source(&source).await.unwrap();
        assert_eq!(rejected.revision.as_deref(), Some(forward.as_str()));
        assert!(
            rejected
                .error
                .as_deref()
                .is_some_and(|error| error.contains("remove and re-add")),
            "{:?}",
            rejected.error
        );
        assert_eq!(revision(&store).await, accepted);
    }
    store.remove_source(&source).await.unwrap();
    let source = add_git_source(&store, &server.remote).await;
    store.check_next().await.unwrap();
    assert_eq!(
        store.source(&source).await.unwrap().revision.as_deref(),
        Some(original.as_str())
    );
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
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    let denied = add_git_source(&store, &denying.remote).await;
    add_git_source(&store, &approving.remote).await;
    while store.check_next().await.unwrap() {}
    assert_eq!(resolved(&store, "a://1").await, 0);
    assert_eq!(resolved(&store, "b://1").await, 0);
    store.remove_source(&denied).await.unwrap();
    add_git_source(&store, &denying.remote).await;
    store.check_next().await.unwrap();
    assert_eq!(resolved(&store, "a://1").await, 1);
    assert_eq!(resolved(&store, "b://1").await, 1);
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
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    let source = add_git_source(&store, &server.remote).await;
    store.check_next().await.unwrap();
    assert_eq!(store.source(&source).await.unwrap().mapping_count, 3);

    let own = "# Different works\na://1 !<=> b://1\n\na://1 <=> b://5";
    save_local(&store, directory.path(), own).await;
    drop(store);

    let updated = server
        .commit("a://1 <=> b://1\n\na://3 <=> b://3\n\n# Changed note\na://4 <=> b://4")
        .await;
    let restarted = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    check(&restarted, &source).await;
    let installed = restarted.source(&source).await.unwrap();
    assert_eq!(installed.revision, Some(updated));
    assert_eq!(installed.mapping_count, 3);

    let clean = tempdir().unwrap();
    let cold = DatabaseRuntime::start(clean.path()).await.unwrap();
    let rebuilt = MappingStore::open(cold.pool(), clean.path()).await.unwrap();
    add_git_source(&rebuilt, &server.remote).await;
    rebuilt.check_next().await.unwrap();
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
    cold.shutdown().await.unwrap();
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
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
    let source = add_git_source(&store, &server.remote).await;
    store.check_next().await.unwrap();
    let before = store.resolve_content(&["a://1".into()]).await.unwrap();
    assert_eq!(before.meanings.len(), 1);
    let relocated = server
        .commit_files(publish(format!("mappings/a+b/12/3{radix}.trk")))
        .await;
    check(&store, &source).await;
    assert_eq!(
        store.source(&source).await.unwrap().revision,
        Some(relocated)
    );
    let after = store.resolve_content(&["a://1".into()]).await.unwrap();
    assert_eq!(after.revision, before.revision);
    assert_eq!(after.meanings, before.meanings);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_new_evaluator_rebuilds_stored_mappings_when_the_catalog_opens() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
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
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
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

async fn check(store: &MappingStore, source: &str) {
    store.request_check(source).await.unwrap();
    store.check_next().await.unwrap();
}

async fn resolved(store: &MappingStore, reference: &str) -> usize {
    let mappings = store.resolve_content(&[reference.into()]).await.unwrap();
    mappings.meanings.len()
}

async fn revision(store: &MappingStore) -> String {
    store.resolve_content(&[]).await.unwrap().revision
}
