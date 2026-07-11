use std::sync::Arc;

use crate::{
    error::Error,
    models::catalog::Item,
    services::connections::ConnectionService,
    storage::catalog::{CatalogStore, Scan},
};

#[derive(Clone)]
pub struct CatalogService {
    pub store: CatalogStore,
    connections: Arc<ConnectionService>,
}

impl CatalogService {
    pub fn new(store: CatalogStore, connections: Arc<ConnectionService>) -> Self {
        Self { store, connections }
    }

    pub async fn scan_next(&self) -> Result<bool, Error> {
        self.store.schedule_scans().await?;
        let Some(scan) = self.store.claim().await? else {
            return Ok(false);
        };
        match self.read(&scan).await {
            Ok(items) => self.store.complete(&scan, &items).await?,
            Err(error) => self.store.fail(&scan, &error.to_string()).await?,
        }
        Ok(true)
    }

    async fn read(&self, scan: &Scan) -> Result<Vec<Item>, Error> {
        let source = self.store.source(scan.source_id).await?;
        self.connections
            .items(source.connection_id, source.key)
            .await
    }
}
