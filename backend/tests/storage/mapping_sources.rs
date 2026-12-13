#![cfg(feature = "embedded-database")]

#[path = "../support/mappings.rs"]
mod mappings;

use std::sync::Arc;

use mappings::{add_git_source, mapping_query, mapping_source};
use tokio::process::Command;
use trakkin::{
    models::mappings::{
        DecideMapping, QueryMappings, ResolveMappingUnits, SaveMapping, TargetMapping,
        TargetMappingSource,
    },
    storage::mappings::{MappingStore, MappingUpdates},
};
use trakkin_fixtures::git::{GitServer, claim_id};

#[tokio::test]
async fn third_party_axes_accept_a_local_veto_and_independent_removal() {
    let directory = tempfile::tempdir().unwrap();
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
    assert_eq!(claim.selected_source.as_ref(), Some(&source.id));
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

#[tokio::test]
async fn removing_and_restoring_a_source_preserves_local_mappings() {
    let directory = tempfile::tempdir().unwrap();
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
    assert_eq!(page.items[0].selected_source.as_ref(), Some(&source));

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
    let directory = tempfile::tempdir().unwrap();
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
