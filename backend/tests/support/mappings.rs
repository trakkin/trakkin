use std::path::Path;

use trakkin::{
    models::mappings::{AddMappingSource, QueryMappings},
    storage::mappings::MappingStore,
};

pub async fn save_local(store: &MappingStore, directory: &Path, text: &str) {
    std::fs::write(directory.join("mappings.trk"), text).unwrap();
    store.refresh_local().await.unwrap();
}

pub async fn add_git_source(store: &MappingStore, repository: &str) -> String {
    let source = store
        .add_source(AddMappingSource {
            display_name: "Reviewed corpus".into(),
            repository: repository.into(),
            branch: "main".into(),
        })
        .await
        .unwrap();
    source.id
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
