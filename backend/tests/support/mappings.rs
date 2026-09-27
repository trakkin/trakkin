use std::path::Path;

use trakkin::{
    models::mappings::{MappingSource, QueryMappings, SaveMappingSource},
    storage::{database::DatabaseRuntime, mappings::MappingStore},
};

pub async fn isolated_database(path: &Path) -> DatabaseRuntime {
    let database = DatabaseRuntime::start(path).await.unwrap();
    sqlx::query("DELETE FROM mapping_sources WHERE kind = 'git'")
        .execute(&database.pool())
        .await
        .unwrap();
    database
}

pub async fn save_local(store: &MappingStore, directory: &Path, text: &str) {
    std::fs::write(directory.join("mappings.trk"), text).unwrap();
    store.refresh_local().await.unwrap();
}

pub async fn add_git_source(store: &MappingStore, url: &str) -> String {
    store
        .save_source(SaveMappingSource {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            id: None,
            display_name: "Reviewed corpus".into(),
            url: url.into(),
            branch: "main".into(),
            interval_minutes: 1,
            enabled: true,
        })
        .await
        .unwrap();
    store
        .sources()
        .await
        .unwrap()
        .sources
        .into_iter()
        .find(|source| source.url == url)
        .unwrap()
        .id
}

pub async fn mapping_source(store: &MappingStore, id: &str) -> MappingSource {
    store
        .sources()
        .await
        .unwrap()
        .sources
        .into_iter()
        .find(|source| source.id == id)
        .unwrap()
}

pub fn mapping_query() -> QueryMappings {
    QueryMappings {
        expected_fingerprint: None,
        source: None,
        search: None,
        operator: None,
        endpoint: None,
        catalog_only: false,
        limit: 50,
        cursor: None,
    }
}
