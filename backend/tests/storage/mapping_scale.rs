use std::{sync::Arc, time::Instant};

use trakkin::{
    models::mappings::{
        QueryMappings, ResolveMappingUnits, SaveMapping, TargetMapping, TargetMappingSource,
    },
    storage::mappings::{MappingStore, MappingUpdates},
};
use trakkin_fixtures::git::{GitServer, claim_id};
use trakkin_mappings_language::{Record, parse};

use crate::support::{
    database::prepared_directory,
    mappings::{self, add_git_source, mapping_query},
};

fn reference(side: &str, index: usize) -> String {
    format!("scale.{side}://work/{index:07}")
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
