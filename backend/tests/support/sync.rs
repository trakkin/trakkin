use std::{path::Path, sync::Arc};

use sqlx::PgPool;
use trakkin::{
    adapters::provider::library::Gateway,
    models::auth::OWNER_ID,
    services::{catalog::CatalogService, sync::SyncService},
    storage::{catalog::CatalogStore, mappings::MappingStore, sync::SyncStore},
};
use uuid::Uuid;

pub async fn open(pool: &PgPool, directory: &Path, gateway: Arc<dyn Gateway>) -> SyncService {
    let catalog = CatalogService {
        store: CatalogStore::new(pool.clone()),
        gateway,
    };
    let mappings = MappingStore::open(pool.clone(), &directory.join("mappings")).await;
    let store = SyncStore::new(pool.clone());
    SyncService::new(catalog, Arc::new(mappings.unwrap()), store)
}

pub async fn scan(catalog: &CatalogService, libraries: impl IntoIterator<Item = Uuid>) {
    for library in libraries {
        catalog.store.queue(OWNER_ID, library).await.unwrap();
        assert!(catalog.scan_next().await.unwrap());
    }
}
