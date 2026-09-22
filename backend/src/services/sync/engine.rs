use std::{collections::BTreeSet, sync::Arc, time::Duration};

use trakkin_provider_sdk::library::MAXIMUM_PAGE_SIZE;
use uuid::Uuid;

use super::{Plan, planner::Watched};
use crate::{
    adapters::provider::library::SourceTarget,
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    mappings::Mappings,
    models::{
        catalog::{Item, Profile},
        sync::{PolicySettings, Route},
    },
    services::catalog::{CatalogService, provider_error},
    storage::{
        mappings::MappingStore,
        policies::{Policy, PolicyStore},
        sync::{RunDetail, SyncStore},
    },
};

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

    pub async fn start(&self, policy: Uuid) -> Result<RunDetail, ApplicationError> {
        let policy = self.policies.policy(policy).await?;
        Ok(self.store.queue_run(policy.id).await?)
    }

    pub async fn plan_next(&self) -> Result<bool, ApplicationError> {
        let Some(run) = self.store.claim_plan().await? else {
            return Ok(false);
        };
        let plan =
            match tokio::time::timeout(Duration::from_secs(240), self.plan(run.policy_id)).await {
                Ok(plan) => plan.map_err(|error| error.message),
                Err(_) => Err("Synchronization planning timed out".into()),
            };
        self.store.finish_plan(&run, plan).await?;
        Ok(true)
    }

    pub async fn schedule_next(&self) -> Result<bool, ApplicationError> {
        Ok(self.store.queue_due().await?)
    }

    async fn checked(
        &self,
        mut settings: PolicySettings,
    ) -> Result<PolicySettings, ApplicationError> {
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

    async fn plan(&self, policy: Option<Uuid>) -> Result<Plan, ApplicationError> {
        let policy = policy.ok_or_else(|| invalid("the policy was removed"))?;
        let route = self.policies.policy(policy).await?.route;
        let target = self.catalog.target(route.destination).await?;
        let profile = self.catalog.profile(&target).await?;
        let items = self.items(route.source).await?;
        let mut destinations = self.items(route.destination).await?;
        destinations.retain(|item| item.state.as_ref().is_some_and(|state| state.tracked));

        let mappings = self.mappings(&items).await?;
        let watched = Watched::new(route.source, &items, &mappings);
        let references = watched.missing_references(&destinations);
        destinations.extend(self.lookup(&target, &profile, references).await?);
        Ok(watched.plan(route.destination, &destinations, &profile))
    }

    async fn items(&self, source: Uuid) -> Result<Vec<Item>, ApplicationError> {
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

    // Finds what the destination knows but doesn't track yet.
    async fn lookup(
        &self,
        target: &SourceTarget,
        profile: &Profile,
        mut references: Vec<String>,
    ) -> Result<Vec<Item>, ApplicationError> {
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
                        self.catalog.store.record(target, &item).await?;
                        found.push(item);
                    }
                }
            }
        }
        Ok(found)
    }
}

fn invalid(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}
