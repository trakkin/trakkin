use std::{path::Path, sync::Arc};

use trakkin::{
    adapters::provider::library::Gateway,
    models::auth::OWNER_ID,
    services::{catalog::CatalogService, sync::SyncService},
    storage::{
        catalog::CatalogStore, database::DatabaseRuntime, mappings::MappingStore, sync::SyncStore,
    },
};
use uuid::Uuid;

pub async fn open(db: &DatabaseRuntime, root: &Path, gateway: Arc<dyn Gateway>) -> SyncService {
    let catalog = CatalogService {
        store: CatalogStore::new(db.pool()),
        gateway,
    };
    let mappings = MappingStore::open(db.pool(), root).await.unwrap();
    SyncService::new(catalog, Arc::new(mappings), SyncStore::new(db.pool()))
}

pub async fn scan(catalog: &CatalogService, sources: impl IntoIterator<Item = Uuid>) {
    for source in sources {
        catalog.store.queue(OWNER_ID, source).await.unwrap();
        assert!(catalog.scan_next().await.unwrap());
    }
}
