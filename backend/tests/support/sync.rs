use std::{path::Path, sync::Arc};

use trakkin::{
    adapters::provider::library::Gateway,
    services::{catalog::CatalogService, sync::SyncService},
    storage::{
        catalog::CatalogStore, database::DatabaseRuntime, mappings::MappingStore,
        policies::PolicyStore, sync::SyncStore,
    },
};
use uuid::Uuid;

pub async fn open(db: &DatabaseRuntime, root: &Path, gateway: Arc<dyn Gateway>) -> SyncService {
    let catalog = CatalogService {
        store: CatalogStore::new(db.pool()),
        gateway,
    };
    let mappings = MappingStore::open(db.pool(), root).await.unwrap();
    SyncService::new(
        PolicyStore::new(db.pool()),
        SyncStore::new(db.pool()),
        catalog,
        Arc::new(mappings),
    )
}

pub async fn scan(catalog: &CatalogService, sources: impl IntoIterator<Item = Uuid>) {
    for source in sources {
        catalog.store.queue(source).await.unwrap();
        assert!(catalog.scan_next().await.unwrap());
    }
}
