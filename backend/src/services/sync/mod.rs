mod planner;

use std::{sync::Arc, time::Duration};

use tokio::sync::Notify;
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::sync::{Plan, PolicySettings, Route, WriteOutcome},
    services::{connections::ConnectionService, mappings::MappingService},
    storage::{
        catalog::CatalogStore,
        policies::{Policy, PolicyStore},
        sync::{Run, SyncStore, SyncStoreError, Write, WriteStatus},
    },
};
use planner::Watched;

const MAXIMUM_ATTEMPTS: i32 = 6;
const MAXIMUM_CONFLICTS: usize = 3;
const FIRST_RETRY: Duration = Duration::from_secs(15);

#[derive(Clone)]
pub struct SyncService {
    pub policies: PolicyStore,
    pub store: SyncStore,
    pub(crate) wake: Arc<Notify>,
    catalog: CatalogStore,
    connections: Arc<ConnectionService>,
    mappings: MappingService,
}

impl SyncService {
    pub fn new(
        policies: PolicyStore,
        store: SyncStore,
        catalog: CatalogStore,
        connections: Arc<ConnectionService>,
        mappings: MappingService,
    ) -> Self {
        Self {
            policies,
            store,
            wake: Arc::default(),
            catalog,
            connections,
            mappings,
        }
    }

    pub async fn create_policy(
        &self,
        settings: PolicySettings,
    ) -> Result<Policy, ApplicationError> {
        let settings = self.checked(settings).await?;
        Ok(self.policies.create(&settings).await?)
    }

    pub async fn update_policy(
        &self,
        id: Uuid,
        settings: PolicySettings,
    ) -> Result<Policy, ApplicationError> {
        let settings = self.checked(settings).await?;
        Ok(self.policies.update(id, &settings).await?)
    }

    pub async fn start(&self, policy: Uuid) -> Result<Run, ApplicationError> {
        let policy = self.policies.policy(policy).await?;
        let run = self.store.create(policy.id).await?;
        self.wake.notify_one();
        Ok(run)
    }

    pub async fn apply(&self, run: Uuid) -> Result<Run, ApplicationError> {
        let run = self.store.apply(run).await?;
        self.wake.notify_one();
        Ok(run)
    }

    pub async fn work(&self) -> Result<bool, ApplicationError> {
        for policy in self.policies.claim_due().await? {
            match self.store.create(policy).await {
                Err(SyncStoreError::RunInProgress) => {}
                run => drop(run?),
            }
        }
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

    async fn checked(
        &self,
        mut settings: PolicySettings,
    ) -> Result<PolicySettings, ApplicationError> {
        settings.display_name = settings.display_name.trim().to_owned();
        if settings.display_name.is_empty() {
            return Err(ApplicationError::new(
                ApplicationErrorCode::InvalidRequest,
                "the policy needs a name",
            ));
        }
        if settings.interval_minutes.is_some_and(|minutes| minutes < 1) {
            return Err(ApplicationError::new(
                ApplicationErrorCode::InvalidRequest,
                "the interval is too short",
            ));
        }
        let Route {
            source,
            destination,
        } = settings.route;
        if source == destination {
            return Err(ApplicationError::new(
                ApplicationErrorCode::InvalidRequest,
                "a library cannot be synchronized with itself",
            ));
        }
        for source in [source, destination] {
            self.catalog.source(source).await?;
        }
        Ok(settings)
    }

    async fn plan(&self, route: Route) -> Result<Plan, ApplicationError> {
        let mappings = self.mappings.load().await?;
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

    async fn write(&self, write: &Write) -> Result<WriteStatus, ApplicationError> {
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
        Err(ApplicationError::new(
            ApplicationErrorCode::InvalidProviderData,
            "the item keeps changing",
        ))
    }
}

fn retry_delay(error: &ApplicationError, attempts: i32) -> Option<Duration> {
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
