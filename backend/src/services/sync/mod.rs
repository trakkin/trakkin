mod planner;

use std::time::Duration;

use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::sync::{Plan, PolicySettings, Route, WriteOutcome},
    services::{
        catalog::{CatalogService, provider_error},
        mappings::MappingService,
    },
    storage::{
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
    catalog: CatalogService,
    mappings: MappingService,
}

impl SyncService {
    pub fn new(
        policies: PolicyStore,
        store: SyncStore,
        catalog: CatalogService,
        mappings: MappingService,
    ) -> Self {
        Self {
            policies,
            store,
            catalog,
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
        Ok(self.store.create(policy.id).await?)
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
        let invalid =
            |message| ApplicationError::new(ApplicationErrorCode::InvalidRequest, message);
        settings.display_name = settings.display_name.trim().to_owned();
        if settings.display_name.is_empty() {
            return Err(invalid("the policy needs a name"));
        }
        if settings.interval_minutes.is_some_and(|minutes| minutes < 1) {
            return Err(invalid("the interval is too short"));
        }
        let Route {
            source,
            destination,
        } = settings.route;
        if source == destination {
            return Err(invalid("a library cannot be synchronized with itself"));
        }
        for source in [source, destination] {
            self.catalog.store.source(source).await?;
        }
        Ok(settings)
    }

    async fn plan(&self, route: Route) -> Result<Plan, ApplicationError> {
        let mappings = self.mappings.load().await?;
        let source = self.catalog.store.source(route.source).await?;
        let destination = self.catalog.store.source(route.destination).await?;
        let items = self.catalog.store.items(&source).await?;
        let mut destinations = self.catalog.store.items(&destination).await?;

        let watched = Watched::new(&items, &mappings);
        let references = watched.missing_references(&destinations);
        if !references.is_empty() {
            let target = self.catalog.store.target(destination.id).await?;
            let found = self
                .catalog
                .gateway
                .lookup(&target, references)
                .await
                .map_err(provider_error)?;
            destinations.extend(found);
        }
        Ok(watched.plan(&destinations))
    }

    async fn write(&self, write: &Write) -> Result<WriteStatus, ApplicationError> {
        let run = self.store.run(write.run_id).await?;
        let target = self.catalog.store.target(run.route.destination).await?;
        let mut change = write.change.clone();
        for _ in 0..MAXIMUM_CONFLICTS {
            let outcome = self
                .catalog
                .gateway
                .write(&target, &change)
                .await
                .map_err(provider_error)?;
            let (item, status) = match outcome {
                WriteOutcome::Applied(item) => (item, Some(WriteStatus::Applied)),
                WriteOutcome::Unchanged(item) => (item, Some(WriteStatus::Unchanged)),
                WriteOutcome::Conflicted(item) => (item, None),
            };
            self.catalog.store.record(target.id, &item).await?;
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
    let advice = error.retry();
    let temporary = advice.map_or(
        error.code == ApplicationErrorCode::ProviderUnavailable,
        |advice| advice.retryable,
    );
    if attempts >= MAXIMUM_ATTEMPTS || !temporary {
        return None;
    }
    let exponent = attempts.saturating_sub(1).unsigned_abs();
    Some(advice.and_then(|advice| advice.after.as_ref()).map_or(
        FIRST_RETRY * 2_u32.pow(exponent),
        |after| {
            Duration::new(
                after.seconds.unsigned_abs(),
                after.nanoseconds.unsigned_abs(),
            )
        },
    ))
}
