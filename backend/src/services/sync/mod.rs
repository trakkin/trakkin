mod planner;

use std::{path::PathBuf, sync::Arc, time::Duration};

use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    error::Error,
    mappings::Mappings,
    models::sync::{Plan, Route, WriteOutcome},
    services::connections::ConnectionService,
    storage::{
        catalog::CatalogStore,
        sync::{Run, SyncStore, Write, WriteStatus},
    },
};
use planner::Watched;

const MAXIMUM_ATTEMPTS: i32 = 6;
const MAXIMUM_CONFLICTS: usize = 3;
const FIRST_RETRY: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct SyncService {
    pub store: SyncStore,
    pub(crate) wake: Arc<Notify>,
    catalog: CatalogStore,
    connections: Arc<ConnectionService>,
    data_directory: PathBuf,
}

impl SyncService {
    pub fn new(
        store: SyncStore,
        catalog: CatalogStore,
        connections: Arc<ConnectionService>,
        data_directory: PathBuf,
    ) -> Self {
        Self {
            store,
            wake: Arc::default(),
            catalog,
            connections,
            data_directory,
        }
    }

    pub async fn start(&self, route: Route) -> Result<Run, Error> {
        for source in [route.source, route.destination] {
            self.catalog.source(source).await?;
        }
        let run = self.store.create(route).await?;
        self.wake.notify_one();
        Ok(run)
    }

    pub async fn apply(&self, run: Uuid) -> Result<Run, Error> {
        let run = self.store.apply(run).await?;
        self.wake.notify_one();
        Ok(run)
    }

    pub async fn work(&self) -> Result<bool, Error> {
        if let Some(run) = self.store.claim_run().await? {
            match self.plan(run.route).await {
                Ok(plan) => self.store.record_plan(run.id, &plan).await?,
                Err(error) => match retry_delay(&error, run.attempts) {
                    Some(delay) => self.store.postpone_run(run.id, delay).await?,
                    None => self.store.fail_run(run.id, &error.to_string()).await?,
                },
            }
            return Ok(true);
        }
        if let Some(write) = self.store.claim_write().await? {
            match self.write(&write).await {
                Ok(status) => self.store.finish_write(&write, status, None).await?,
                Err(error) => {
                    let message = error.to_string();
                    match retry_delay(&error, write.attempts) {
                        Some(delay) => {
                            tracing::info!(run = %write.run_id, ?delay, %error, "waiting to write");
                            self.store.postpone_writes(&write, delay, &message).await?;
                        }
                        None => {
                            let status = WriteStatus::Failed;
                            self.store
                                .finish_write(&write, status, Some(&message))
                                .await?;
                        }
                    }
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    async fn plan(&self, route: Route) -> Result<Plan, Error> {
        let mappings = Mappings::load(&self.data_directory)?;
        let source = self.catalog.source(route.source).await?;
        let destination = self.catalog.source(route.destination).await?;
        let items = self.catalog.items(&source).await?;
        let mut destinations = self.catalog.items(&destination).await?;

        let watched = Watched::new(&items, &mappings);
        let references = watched.missing_references(&destinations);
        if !references.is_empty() {
            let found = self
                .connections
                .lookup(destination.connection_id, destination.key, references)
                .await?;
            destinations.extend(found);
        }
        Ok(watched.plan(&destinations))
    }

    async fn write(&self, write: &Write) -> Result<WriteStatus, Error> {
        let run = self.store.run(write.run_id).await?;
        let destination = self.catalog.source(run.route.destination).await?;
        let mut change = write.change.clone();
        for _ in 0..MAXIMUM_CONFLICTS {
            let outcome = self
                .connections
                .write(destination.connection_id, destination.key.clone(), &change)
                .await?;
            let (item, status) = match outcome {
                WriteOutcome::Applied(item) => (item, Some(WriteStatus::Applied)),
                WriteOutcome::Unchanged(item) => (item, Some(WriteStatus::Unchanged)),
                WriteOutcome::Conflicted(item) => (item, None),
            };
            self.catalog.record(destination.id, &item).await?;
            if let Some(status) = status {
                return Ok(status);
            }
            // The item changed after the comparison. Only what it still lacks is written.
            change.fields.retain(|value| !item.has_reached(value));
            if change.fields.is_empty() {
                return Ok(WriteStatus::Unchanged);
            }
            change.destination = item;
        }
        Err(Error::InvalidProviderData("the item keeps changing"))
    }
}

fn retry_delay(error: &Error, attempts: i32) -> Option<Duration> {
    if attempts >= MAXIMUM_ATTEMPTS || !error.is_temporary() {
        return None;
    }
    let exponent = attempts.saturating_sub(1).unsigned_abs();
    Some(
        error
            .retry_after()
            .unwrap_or(FIRST_RETRY * 2_u32.pow(exponent)),
    )
}
