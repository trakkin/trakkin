use std::{collections::BTreeSet, sync::Arc, time::Duration};

use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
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

    pub async fn scan(&self, source: Uuid) -> Result<Scan, ApplicationError> {
        let scan = self.store.queue(source).await?;
        self.wake.notify_one();
        Ok(scan)
    }

    pub async fn scan_next(&self) -> Result<bool, ApplicationError> {
        self.store.schedule_scans().await?;
        let Some(scan) = self.store.claim().await? else {
            return Ok(false);
        };
        match self.read(&scan).await {
            Ok(()) => self.store.complete(&scan).await?,
            Err(error) => self.store.fail(&scan, &error.to_string()).await?,
        }
        Ok(true)
    }

    async fn read(&self, scan: &Scan) -> Result<(), ApplicationError> {
        let source = self.store.source(scan.source_id).await?;
        let mut cursors = BTreeSet::new();
        let mut cursor = None;
        loop {
            let (items, next) = self.read_page(&source, cursor).await?;
            self.store.record_page(scan, &items).await?;
            cursor = next;
            match &cursor {
                None => return Ok(()),
                Some(cursor) if !cursors.insert(cursor.clone()) => {
                    return Err(ApplicationError::new(
                        ApplicationErrorCode::InvalidProviderData,
                        "the provider repeated a page",
                    ));
                }
                Some(_) => {}
            }
        }
    }

    async fn read_page(
        &self,
        source: &Source,
        cursor: Option<String>,
    ) -> Result<(Vec<Item>, Option<String>), ApplicationError> {
        let mut waits = 0;
        loop {
            let result = self
                .connections
                .items(source.connection_id, source.key.clone(), cursor.clone())
                .await;
            let error = result.as_ref().err();
            let Some(delay) = error.and_then(ApplicationError::retry_after) else {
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
