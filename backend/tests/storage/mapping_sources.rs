#![cfg(feature = "embedded-database")]

#[path = "../support/mappings.rs"]
mod mappings;

use mappings::{add_git_source, save_local};
use tokio::process::Command;
use trakkin::storage::{database::DatabaseRuntime, mappings::MappingStore};
use trakkin_fixtures::git::GitServer;

#[tokio::test]
async fn third_party_axes_accept_an_own_denial_and_independent_removal() {
    let directory = tempfile::tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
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
    store.check_next().await.unwrap();
    let source = store.source(&source_id).await.unwrap();
    assert_eq!(source.mapping_count, 1, "{:?}", source.error);
    let roots = ["loom.example://bolt/1".into()];
    let imported = store.resolve_content(&roots).await.unwrap();
    assert_eq!(imported.meanings.len(), 1);
    save_local(
        &store,
        directory.path(),
        "# Different works
loom.example://bolt/1 :: pick(pick=1..3) !<=> pattern.example://cloth/2 :: row(row=4..6)",
    )
    .await;
    let denied = store.resolve_content(&roots).await.unwrap();
    assert!(denied.meanings.is_empty());
    assert_eq!(denied.denials.len(), 1);
    store.remove_source(&source.id).await.unwrap();
    let removed = store.resolve_content(&roots).await.unwrap();
    assert_eq!(removed.denials, denied.denials);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn removing_and_restoring_a_source_preserves_own_mappings() {
    let directory = tempfile::tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = MappingStore::open(database.pool(), directory.path())
        .await
        .unwrap();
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
    save_local(
        &store,
        directory.path(),
        "fixture.e://item/1 <=> fixture.f://item/1",
    )
    .await;
    let source = add_git_source(&store, &repository.remote).await;
    store.check_next().await.unwrap();
    assert_eq!(store.source(&source).await.unwrap().mapping_count, 3);

    repository
        .commit(
            "fixture.a://item/1 <=> fixture.b://item/1
fixture.a://item/2 => fixture.b://item/4
fixture.c://item/1 <=> fixture.d://item/1",
        )
        .await;
    store.request_check(&source).await.unwrap();
    store.check_next().await.unwrap();
    assert_eq!(store.source(&source).await.unwrap().mapping_count, 3);

    let roots = ["a://item/1", "a://item/2", "c://item/1", "e://item/1"]
        .map(|reference| format!("fixture.{reference}"));
    let before = store.resolve_content(&roots).await.unwrap();
    assert_eq!(before.meanings.len(), 4);
    store.remove_source(&source).await.unwrap();
    let removed = store.resolve_content(&roots).await.unwrap();
    assert_eq!(removed.meanings.len(), 1);

    let restored = add_git_source(&store, &repository.remote).await;
    store.check_next().await.unwrap();
    let source = store.source(&restored).await.unwrap();
    assert_eq!(source.mapping_count, 3);
    let after = store.resolve_content(&roots).await.unwrap();
    assert_eq!(after.meanings, before.meanings);
    assert_eq!(after.diagnostics, before.diagnostics);
    database.shutdown().await.unwrap();
}
