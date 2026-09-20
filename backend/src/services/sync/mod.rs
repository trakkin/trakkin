mod planner;

use std::{collections::BTreeSet, sync::Arc, time::Duration};

use trakkin_provider_sdk::library::MAXIMUM_PAGE_SIZE;
use uuid::Uuid;

use crate::{
    adapters::provider::library::{self, SourceTarget, WriteOutcome},
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    mappings::Mappings,
    models::{
        catalog::Item,
        sync::{Operation, Plan, PolicySettings, Route},
    },
    services::catalog::{CatalogService, provider_error},
    storage::{
        mappings::MappingStore,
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
    pub catalog: CatalogService,
    pub mappings: Arc<MappingStore>,
}

impl SyncService {
    pub fn new(
        policies: PolicyStore,
        store: SyncStore,
        catalog: CatalogService,
        mappings: Arc<MappingStore>,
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
            self.catalog.store.require(source).await?;
        }
        Ok(settings)
    }

    async fn plan(&self, route: Route) -> Result<Plan, ApplicationError> {
        let items = self.items(route.source).await?;
        let mappings = self.mappings(&items).await?;
        let mut destinations = self.items(route.destination).await?;

        let watched = Watched::new(&items, &mappings);
        let references = watched.missing_references(&destinations);
        if !references.is_empty() {
            let target = self.catalog.target(route.destination).await?;
            destinations.extend(self.lookup(&target, references).await?);
        }
        Ok(watched.plan(&destinations))
    }

    async fn items(&self, source: Uuid) -> Result<Vec<Item>, ApplicationError> {
        let scan = self.catalog.store.latest(source).await?;
        if scan.and_then(|scan| scan.last_complete_at).is_none() {
            return Err(ApplicationError::new(
                ApplicationErrorCode::SourceNotScanned,
                "one of the libraries has not been read yet",
            ));
        }
        let items = self.catalog.store.items(&[source]).await?;
        Ok(items.into_iter().map(|(_, item)| item).collect())
    }

    async fn mappings(&self, items: &[Item]) -> Result<Mappings, ApplicationError> {
        let roots: BTreeSet<_> = items.iter().flat_map(Item::address_roots).collect();
        let content = self
            .mappings
            .resolve_content(&Vec::from_iter(roots))
            .await?;
        for message in content.diagnostics {
            tracing::warn!(%message, "a mapping was left out");
        }
        Ok(Mappings::new(content.meanings.iter().map(Arc::as_ref)))
    }

    async fn lookup(
        &self,
        target: &SourceTarget,
        mut references: Vec<String>,
    ) -> Result<Vec<Item>, ApplicationError> {
        let profile = self.catalog.profile(target).await?;
        references.retain(|reference| {
            reference
                .split_once("://")
                .is_some_and(|(namespace, _)| profile.acquires(namespace))
        });
        let mut found = Vec::new();
        let mut keys = BTreeSet::new();
        for references in references.chunks(MAXIMUM_PAGE_SIZE as usize) {
            let lookups = self
                .catalog
                .gateway
                .lookup(target, references.to_vec())
                .await
                .map_err(provider_error)?;
            for lookup in lookups {
                let items = lookup
                    .outcome
                    .map_err(IntoApplicationError::into_application_error)?;
                for mut item in items {
                    if keys.insert(item.key.clone()) {
                        profile.apply_to(&mut item);
                        found.push(item);
                    }
                }
            }
        }
        Ok(found)
    }

    async fn write(&self, write: &Write) -> Result<WriteStatus, ApplicationError> {
        let run = self.store.run(write.run_id).await?;
        let target = self.catalog.target(run.route.destination).await?;
        let mut change = write.change.clone();
        for _ in 0..MAXIMUM_CONFLICTS {
            let destination = &change.destination;
            let tracked = destination
                .state
                .as_ref()
                .is_some_and(|state| state.tracked);
            let request = library::Write {
                operation_id: write.id,
                item: destination.key.clone(),
                fields: change.fields.clone(),
                operation: if tracked {
                    Operation::Update
                } else {
                    Operation::Create
                },
                expected_revision: destination.revision().map(str::to_owned),
            };
            let outcome = self
                .catalog
                .gateway
                .write_batch(&target, vec![request])
                .await
                .map_err(provider_error)?
                .remove(&destination.key);
            let (item, status) = match outcome {
                Some(WriteOutcome::Applied(item)) => (item, Some(WriteStatus::Applied)),
                Some(WriteOutcome::Unchanged(item)) => (item, Some(WriteStatus::Unchanged)),
                Some(WriteOutcome::Conflicted(item)) => (item, None),
                Some(WriteOutcome::Rejected(message)) => {
                    return Err(ApplicationError::new(
                        ApplicationErrorCode::ProviderInvalidInput,
                        message,
                    ));
                }
                Some(WriteOutcome::Uncertain(message)) => {
                    return Err(ApplicationError::new(
                        ApplicationErrorCode::ProviderUnavailable,
                        format!("nothing confirms the write: {message}"),
                    ));
                }
                None => return Err(invalid_data("the provider did not answer a write")),
            };
            self.catalog.store.record(&target, &item).await?;
            if let Some(status) = status {
                return Ok(status);
            }
            // The item changed after the comparison. Only what it still lacks is written.
            change.fields.retain(|value| !item.has_reached(value));
            if change.fields.is_empty() {
                return Ok(WriteStatus::Unchanged);
            }
            change.destination = *item;
        }
        Err(invalid_data("the item keeps changing"))
    }
}

fn invalid_data(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidProviderData, message)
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
