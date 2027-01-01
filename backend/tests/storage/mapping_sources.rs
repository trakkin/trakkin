use std::{collections::BTreeSet, fs, time::Duration};

use time::OffsetDateTime;
use trakkin::{
    models::mappings::{
        DecideMapping, LOCAL_SOURCE, OrderMappingSourcesRequest, QueryMappings,
        ResolveMappingUnits, SaveMappingSource, SetMappingSourceEnabled, TargetMapping,
        TargetMappingSource,
    },
    storage::mappings::{MappingStore, MappingUpdates},
};
use trakkin_fixtures::git::{GitServer, assertion_id};

use crate::support::{
    database::TestDatabase,
    mappings::{
        self, Followed, add_git_source, claims, git_source, mapping_query, mapping_source, save,
    },
};

const ORIGINAL: &str = "a://1 <=> b://1";
const CORRECTION: &str = "a://1 <=> b://2";

async fn reject(store: &MappingStore, statement: &str) {
    let command = DecideMapping {
        expected_fingerprint: store.state().await.unwrap().fingerprint,
        mapping_id: assertion_id(statement),
        rejected: true,
    };
    store.decide(command).await.unwrap();
}

async fn prefer(followed: &Followed) {
    let command = OrderMappingSourcesRequest {
        expected_fingerprint: followed.store.state().await.unwrap().fingerprint,
        source_ids: vec![followed.source.clone(), LOCAL_SOURCE.into()],
    };
    followed.store.order_sources(command).await.unwrap();
}

async fn delete(followed: &Followed) {
    let command = TargetMappingSource {
        expected_fingerprint: followed.store.state().await.unwrap().fingerprint,
        id: followed.source.clone(),
    };
    followed.store.delete_source(command).await.unwrap();
}

#[tokio::test]
async fn renaming_a_source_keeps_its_health_and_moving_it_resets_it() {
    let database = TestDatabase::create().await;
    let store = mappings::open(&database).await;
    let url = "https://example.invalid/corpus.git";
    let source = add_git_source(&store, url).await;
    sqlx::query(
        r#"
UPDATE mapping_sources SET
    last_error = 'Remote unavailable',
    consecutive_failures = 2,
    last_checked_at = current_timestamp,
    last_successful_check_at = current_timestamp,
    check_started_at = current_timestamp
WHERE id = $1
"#,
    )
    .bind(&source)
    .execute(&database.pool)
    .await
    .unwrap();
    let mut expected = mapping_source(&store, &source).await;
    expected.display_name = "Renamed community".into();
    let renamed = SaveMappingSource {
        id: Some(source.clone()),
        display_name: expected.display_name.clone(),
        ..git_source(&store, url).await
    };
    store.save_source(renamed).await.unwrap();
    assert_eq!(mapping_source(&store, &source).await, expected);
    let moved = SaveMappingSource {
        id: Some(source.clone()),
        branch: "another-branch".into(),
        ..git_source(&store, url).await
    };
    store.save_source(moved).await.unwrap();
    let moved = mapping_source(&store, &source).await;
    assert!(moved.last_error.is_none());
    assert!(moved.check_started_at.is_none());
    assert!(moved.last_successful_check_at.is_none());
    assert!(moved.last_checked_at.is_none());
    assert_eq!(moved.consecutive_failures, 0);
    assert_ne!(moved.next_check_at, expected.next_check_at);
}

#[tokio::test]
async fn a_check_is_released_on_shutdown_and_recovered_after_a_crash() {
    let database = TestDatabase::create().await;
    let server = GitServer::open(database.path()).await;
    let store = mappings::open(&database).await;
    let followed = Followed::connect(store.clone(), server).await;
    let pause = &followed.server.service.pause;
    pause.send_replace(true);
    let (stop, shutdown) = tokio::sync::watch::channel(false);
    let updates = MappingUpdates::new(store.clone());
    let worker = tokio::spawn(async move {
        updates
            .poll_due(OffsetDateTime::now_utc(), Some(&shutdown))
            .await
    });
    followed.server.wait_for_fetch().await;
    let in_flight = followed.state().await;
    assert!(in_flight.check_started_at.is_some());

    stop.send_replace(true);
    let stopped = tokio::time::timeout(Duration::from_secs(5), worker).await;
    stopped.unwrap().unwrap().unwrap();
    let cancelled = followed.state().await;
    assert!(cancelled.check_started_at.is_none());
    assert_eq!(cancelled.last_checked_at, in_flight.last_checked_at);
    assert_eq!(cancelled.next_check_at, in_flight.next_check_at);
    pause.send_replace(false);

    sqlx::query(
        r#"
UPDATE mapping_sources
SET check_started_at = current_timestamp - INTERVAL '16 minutes'
"#,
    )
    .execute(&database.pool)
    .await
    .unwrap();
    MappingUpdates::new(store)
        .poll_due(OffsetDateTime::now_utc(), None)
        .await
        .unwrap();
    let source = followed.state().await;
    assert!(source.check_started_at.is_none());
    assert!(source.last_checked_at.is_some());
    assert!(source.next_check_at > source.last_checked_at);
}

#[tokio::test]
async fn a_failed_import_keeps_the_last_good_commit_and_local_exclusions() {
    let database = TestDatabase::create().await;
    let followed = Followed::import(&database, ORIGINAL).await;
    let store = &followed.store;
    let installed = followed.state().await;
    assert!(installed.revision.is_some());
    reject(store, ORIGINAL).await;
    let blocked = store.state().await.unwrap();
    assert_eq!((blocked.active, blocked.rejected), (0, 1));
    assert!(claims(store, ["a://1"]).await[0].is_empty());

    let broken = [("manifest.toml".into(), "not a corpus".into())].into();
    followed.server.commit_files(broken).await;
    followed.check_after(1).await;
    let failed = followed.state().await;
    assert_eq!(failed.revision, installed.revision);
    assert_eq!(failed.consecutive_failures, 1);
    assert_eq!(store.state().await.unwrap(), blocked);

    let updated = format!(
        "{ORIGINAL}\n\narchive.private://collection/17 :: entry(order=published, entry=4..6) => tracker.private://work/9 :: step(step=1..3)"
    );
    let updated = followed.server.commit(&updated).await;
    followed.check_after(4).await;
    let refreshed = followed.state().await;
    assert_eq!(refreshed.revision, Some(updated));
    assert_eq!(refreshed.consecutive_failures, 0);
    assert_eq!(
        claims(store, ["archive.private://collection/17"]).await[0].len(),
        1
    );
    let revert = TargetMapping {
        expected_fingerprint: store.state().await.unwrap().fingerprint,
        mapping_id: assertion_id(ORIGINAL),
    };
    let after = store.revert(revert).await.unwrap();
    assert_eq!((after.active, after.rejected), (2, 0));
}

#[tokio::test]
async fn a_lost_cache_can_move_forward_but_rewritten_history_needs_a_new_source() {
    let database = TestDatabase::create().await;
    let mut followed = Followed::import(&database, ORIGINAL).await;
    let store = followed.store.clone();
    let original = followed.state().await.revision.unwrap();
    let initial = store.state().await.unwrap();
    followed.check_after(1).await;
    assert_eq!(store.state().await.unwrap(), initial);
    let cache = database.path().join("mappings").join(&followed.source);
    fs::remove_dir_all(&cache).unwrap();
    let forward = followed.server.commit(CORRECTION).await;
    followed.check_after(2).await;
    assert_eq!(followed.state().await.revision.as_ref(), Some(&forward));
    let accepted = store.query(mapping_query()).await.unwrap();
    assert_eq!(accepted.items[0].mapping_id, assertion_id(CORRECTION));

    followed.server.rewind(&original).await;
    for (minutes, clears_cache) in [(3, false), (10, true)] {
        if clears_cache {
            fs::remove_dir_all(&cache).unwrap();
        }
        followed.check_after(minutes).await;
        let rejected = followed.state().await;
        assert_eq!(rejected.revision.as_ref(), Some(&forward));
        let error = rejected.last_error.unwrap();
        assert!(error.contains("remove and re-add"), "{error}");
        assert_eq!(store.query(mapping_query()).await.unwrap(), accepted);
    }
    delete(&followed).await;
    followed.source = add_git_source(&store, &followed.server.remote).await;
    followed.check_after(15).await;
    assert_eq!(followed.state().await.revision, Some(original));
    let claims = claims(&store, ["b://1", "b://2"]).await;
    assert_eq!((claims[0].len(), claims[1].len()), (1, 0));
}

#[tokio::test]
async fn sources_win_in_their_order_and_local_exclusions_stay() {
    let database = TestDatabase::create().await;
    let followed = Followed::import(
        &database,
        "# Remote\na://1 <=> b://1\n\na://2 <=> b://2\n\na://3 <=> b://3",
    )
    .await;
    let store = &followed.store;
    save(store, "# Local\na://1 <=> b://1").await;
    save(store, "# Different works\nb://3 !<=> a://3").await;
    let first = async || {
        let query = QueryMappings {
            endpoint: Some("a://1".into()),
            ..mapping_query()
        };
        store.query(query).await.unwrap().items.remove(0)
    };
    let denied = async || {
        let claims = claims(store, ["a://3", "b://3"]).await;
        claims.iter().all(Vec::is_empty)
    };
    assert_eq!(first().await.metadata, [" Local"]);
    assert!(denied().await);

    prefer(&followed).await;
    let row = first().await;
    assert_eq!(row.selected_source, followed.source);
    assert_eq!(row.metadata, [" Remote"]);
    assert!(!denied().await);

    reject(store, "a://1 <=> b://1").await;
    let blocked = store.state().await.unwrap();
    let disabled = store
        .set_source_enabled(SetMappingSourceEnabled {
            expected_fingerprint: blocked.fingerprint,
            id: followed.source.clone(),
            enabled: false,
        })
        .await
        .unwrap();
    assert_eq!(disabled.rejected, blocked.rejected);
    let restored = store
        .revert(TargetMapping {
            expected_fingerprint: disabled.fingerprint,
            mapping_id: row.mapping_id,
        })
        .await
        .unwrap();
    assert_eq!(restored.rejected, blocked.rejected - 1);
    assert_eq!(first().await.metadata, [" Local"]);
}

#[tokio::test]
async fn an_import_after_a_restart_equals_a_first_import_with_the_same_local_changes() {
    async fn change_locally(store: &MappingStore) {
        reject(store, "a://1 <=> b://1").await;
        save(store, "a://1 <=> b://5").await;
    }

    let database = TestDatabase::create().await;
    let followed = Followed::import(
        &database,
        "a://1 <=> b://1\n\na://2 <=> b://2\n\n# Kept note\na://4 <=> b://4",
    )
    .await;
    change_locally(&followed.store).await;
    let installed = followed.store.query(mapping_query()).await.unwrap();

    let updated = "a://1 <=> b://1\n\na://3 <=> b://3\n\n# Changed note\na://4 <=> b://4";
    let revision = followed.server.commit(updated).await;
    let restarted = mappings::open(&database).await;
    assert_eq!(restarted.query(mapping_query()).await.unwrap(), installed);
    MappingUpdates::new(restarted.clone())
        .poll_due(OffsetDateTime::now_utc() + time::Duration::minutes(2), None)
        .await
        .unwrap();
    let state = mapping_source(&restarted, &followed.source).await;
    assert_eq!(state.revision, Some(revision));
    let imported = QueryMappings {
        source: Some(followed.source.clone()),
        ..mapping_query()
    };
    let rows = restarted.query(imported).await.unwrap().items;
    let rows = rows
        .iter()
        .map(|row| (row.canonical_record.as_str(), row.rejected))
        .collect::<BTreeSet<_>>();
    assert_eq!(
        rows,
        [
            ("a://1 <=> b://1\n", true),
            ("a://3 <=> b://3\n", false),
            ("# Changed note\na://4 <=> b://4\n", false),
        ]
        .into()
    );

    let fresh = TestDatabase::create().await;
    let fresh = Followed::import(&fresh, updated).await.store;
    change_locally(&fresh).await;
    let references = [
        "a://1", "b://1", "a://2", "b://2", "a://3", "a://4", "b://5",
    ];
    let expected = claims(&fresh, references).await;
    assert_eq!(expected[0], [assertion_id("a://1 <=> b://5")]);
    assert_eq!(claims(&restarted, references).await, expected);
}

#[tokio::test]
async fn a_source_without_an_interval_is_only_checked_on_request() {
    let database = TestDatabase::create().await;
    let followed = Followed::import(&database, "a://1 <=> b://1").await;
    let store = &followed.store;
    let manual = SaveMappingSource {
        id: Some(followed.source.clone()),
        interval_minutes: None,
        ..git_source(store, &followed.server.remote).await
    };
    store.save_source(manual).await.unwrap();
    let revision = followed.server.commit("a://2 <=> b://2").await;
    let week = 7 * 24 * 60;
    followed.check_after(week).await;
    let waiting = followed.state().await;
    assert_eq!(waiting.next_check_at, None);
    assert_ne!(waiting.revision.as_ref(), Some(&revision));

    store
        .refresh_source(TargetMappingSource {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            id: followed.source.clone(),
        })
        .await
        .unwrap();
    followed.check_after(week).await;
    let checked = followed.state().await;
    assert_eq!(checked.revision, Some(revision));
    assert_eq!(checked.next_check_at, None);
}

#[tokio::test]
async fn a_source_that_moves_to_another_repository_replaces_its_mappings() {
    let database = TestDatabase::create().await;
    let followed = Followed::import(&database, "a://1 <=> b://1").await;
    let store = &followed.store;
    let before = store.state().await.unwrap();
    let second = GitServer::open(&database.path().join("second")).await;
    let revision = second.commit("c://1 <=> d://1").await;
    let moved = SaveMappingSource {
        id: Some(followed.source.clone()),
        ..git_source(store, &second.remote).await
    };
    let pending = store.save_source(moved).await.unwrap();
    assert_ne!(pending.evaluation_revision, before.evaluation_revision);
    assert_eq!(pending.active, 0);
    let awaiting = followed.state().await;
    assert_eq!(awaiting.cached_records, 0);
    assert!(awaiting.last_updated_at.is_none());

    followed.check_after(1).await;
    let moved = followed.state().await;
    assert_eq!(moved.revision, Some(revision));
    assert_eq!(moved.consecutive_failures, 0);
    let page = store.query(mapping_query()).await.unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].canonical_statement, "c://1 <=> d://1");
}

#[tokio::test]
async fn a_mapping_keeps_its_meaning_between_shards_and_cannot_be_in_two() {
    let manifest = "version = 1\ninstance = \"fixture\"\nlicenses = [\"CC0-1.0\"]\n[namespaces]\na = {}\nb = {}\n";
    let record = "a://1 <=> b://1\n";
    let radix = &assertion_id(record)["v1:".len()..][..1];
    let first = "mappings/a+b/12/3.trk".to_owned();
    let split = format!("mappings/a+b/12/3{radix}.trk");
    let duplicate = "mappings/a+b/45/6.trk".to_owned();

    let database = TestDatabase::create().await;
    let server = GitServer::open(database.path()).await;
    let followed = Followed::connect(mappings::open(&database).await, server).await;
    let publish = async |shards: &[&String]| {
        let shards = shards
            .iter()
            .map(|path| ((*path).clone(), record.to_owned()));
        let files = shards.chain([("manifest.toml".to_owned(), manifest.to_owned())]);
        followed.server.commit_files(files.collect()).await
    };
    publish(&[&first]).await;
    followed.check_after(0).await;
    let before = followed.store.query(mapping_query()).await.unwrap();
    assert_eq!(before.items[0].mapping_id, assertion_id(record));
    let meaning = followed.store.state().await.unwrap().evaluation_revision;

    let relocated = publish(&[&split]).await;
    followed.check_after(1).await;
    assert_eq!(followed.state().await.revision.as_ref(), Some(&relocated));
    let state = followed.store.state().await.unwrap();
    assert_eq!(state.evaluation_revision, meaning);
    let after = followed.store.query(mapping_query()).await.unwrap();
    assert_eq!(after.items, before.items);

    publish(&[&split, &duplicate]).await;
    followed.check_after(2).await;
    let failed = followed.state().await;
    assert!(failed.last_error.is_some());
    assert_eq!(failed.revision, Some(relocated));
    let after = followed.store.query(mapping_query()).await.unwrap();
    assert_eq!(after.items, before.items);
}

#[tokio::test]
async fn a_source_can_be_removed_and_added_again_without_touching_local_mappings() {
    let database = TestDatabase::create().await;
    let mut followed = Followed::import(
        &database,
        "a://1 <=> b://1\na://2 => b://2\n# Different works\na://3 !<=> b://3",
    )
    .await;
    let store = followed.store.clone();
    save(&store, "e://1 <=> f://1").await;
    let state = store.state().await.unwrap();
    assert_eq!((state.records, state.rejected), (4, 1));

    let changed = "a://1 <=> b://1\na://2 => b://4\nc://1 <=> d://1";
    followed.server.commit(changed).await;
    followed.check_after(1).await;
    let state = store.state().await.unwrap();
    assert_eq!((state.records, state.rejected), (4, 0));
    let references = ["a://1", "a://2", "b://4", "c://1", "b://2", "e://1"];
    let before = claims(&store, references).await;
    assert!(before[..4].iter().all(|claims| claims.len() == 1));
    assert!(before[4].is_empty());

    delete(&followed).await;
    let removed = claims(&store, references).await;
    assert!(removed[..5].iter().all(Vec::is_empty));
    assert_eq!(removed[5], before[5]);

    followed.source = add_git_source(&store, &followed.server.remote).await;
    followed.check_after(2).await;
    assert_eq!(claims(&store, references).await, before);
    let units = ResolveMappingUnits {
        expected_fingerprint: None,
        unit_keys: references.map(String::from).into(),
    };
    let resolved = store.resolve_units(units).await.unwrap();
    assert!(resolved.diagnostics.is_empty());
}
