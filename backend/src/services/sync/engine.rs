use std::{sync::Arc, time::Duration};

use uuid::Uuid;

use super::Plan;
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::sync::{PolicySettings, Route},
    services::catalog::CatalogService,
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
        let refreshed = self.acquire(route).await?;
        self.capture(route).await?.plan(route, &refreshed)
    }
}

fn invalid(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}
