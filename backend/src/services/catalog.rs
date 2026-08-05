use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use tokio::sync::Notify;
use trakkin_provider_sdk::ClientError;
use uuid::Uuid;

use crate::{
    error::Error,
    models::catalog::{Item, Source},
    services::connections::ConnectionService,
    storage::catalog::{CatalogStore, Scan},
};

const MAXIMUM_WAITS: usize = 3;
const MAXIMUM_WAIT: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub struct CatalogService {
    pub store: CatalogStore,
    pub(crate) wake: Arc<Notify>,
    connections: Arc<ConnectionService>,
}

impl CatalogService {
    pub fn new(store: CatalogStore, connections: Arc<ConnectionService>) -> Self {
        Self {
            store,
            wake: Arc::default(),
            connections,
        }
    }

    pub async fn scan(&self, source: Uuid) -> Result<Scan, Error> {
        let scan = self.store.queue(source).await?;
        self.wake.notify_one();
        Ok(scan)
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
        let mut items = BTreeMap::new();
        let mut cursors = BTreeSet::new();
        let mut cursor = None;
        loop {
            let (page, next) = self.read_page(&source, cursor).await?;
            items.extend(page.into_iter().map(|item| (item.key.clone(), item)));
            cursor = next;
            match &cursor {
                None => return Ok(items.into_values().collect()),
                Some(cursor) if !cursors.insert(cursor.clone()) => {
                    return Err(Error::InvalidProviderData("the provider repeated a page"));
                }
                Some(_) => {}
            }
        }
    }

    async fn read_page(
        &self,
        source: &Source,
        cursor: Option<String>,
    ) -> Result<(Vec<Item>, Option<String>), Error> {
        let mut waits = 0;
        loop {
            let result = self
                .connections
                .items(source.connection_id, source.key.clone(), cursor.clone())
                .await;
            let Err(Error::Provider(ClientError::Provider(failure))) = &result else {
                return result;
            };
            let Some(delay) = failure.retry.delay() else {
                return result;
            };
            if waits == MAXIMUM_WAITS || delay > MAXIMUM_WAIT {
                return result;
            }
            waits += 1;
            tracing::info!(source = %source.id, ?delay, "waiting before reading on");
            tokio::time::sleep(delay).await;
        }
    }
}
