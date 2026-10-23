use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use uuid::Uuid;

use super::{
    Policy, PolicyDraft, Preview, PreviewRequest, PreviewService, policy::validate_request,
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    services::catalog::CatalogService,
    storage::{
        mappings::MappingStore,
        sync::{RunDetail, SyncStore},
    },
};

#[derive(Clone)]
pub struct SyncService {
    pub preview: PreviewService,
    pub catalog: CatalogService,
    pub store: SyncStore,
}

impl SyncService {
    pub fn new(catalog: CatalogService, mappings: Arc<MappingStore>, store: SyncStore) -> Self {
        let preview = PreviewService {
            catalog: catalog.clone(),
            mappings,
        };
        Self {
            catalog,
            preview,
            store,
        }
    }

    pub async fn save_policy(
        &self,
        user_id: Uuid,
        existing: Option<(Uuid, i64)>,
        draft: PolicyDraft,
    ) -> Result<Policy, ApplicationError> {
        validate_request(&draft.request)?;
        if draft.name.trim().is_empty() || draft.name.len() > 160 {
            return Err(invalid("policy name must contain between 1 and 160 bytes"));
        }
        let mut destinations: BTreeSet<_> = draft.request.destinations.iter().copied().collect();
        for policy in self.store.policies(user_id).await? {
            if policy.draft.enabled && existing.is_none_or(|(id, _)| policy.id != id) {
                destinations.extend(policy.draft.request.destinations);
            }
        }
        let mut profiles = BTreeMap::new();
        destinations.extend(&draft.request.sources);
        for destination in destinations {
            if let Ok(target) = self.catalog.target(user_id, destination).await
                && let Ok(profile) = self.catalog.profile(&target).await
            {
                profiles.insert(destination, profile);
            }
        }
        Ok(self
            .store
            .save_policy(user_id, existing, draft, &profiles)
            .await?)
    }

    pub async fn preview_request(
        &self,
        user_id: Uuid,
        request: &PreviewRequest,
    ) -> Result<Preview, ApplicationError> {
        self.preview.preview(user_id, request).await
    }

    pub async fn start(
        &self,
        user_id: Uuid,
        id: Uuid,
        preview: bool,
    ) -> Result<RunDetail, ApplicationError> {
        Ok(self.store.queue_run(user_id, id, preview).await?)
    }

    pub async fn plan_next(&self) -> Result<bool, ApplicationError> {
        let Some(run) = self.store.claim_plan().await? else {
            return Ok(false);
        };
        let plan = tokio::time::timeout(Duration::from_secs(240), async {
            let id = run
                .policy_id
                .ok_or_else(|| invalid("the policy was removed"))?;
            let policy = self.store.policy(run.user_id, id).await?;
            if policy.revision != run.policy_revision {
                return Err(invalid("the policy changed before planning"));
            }
            let mut request = policy.draft.request;
            let acquired = self.preview.acquire(run.user_id, &mut request).await?;
            self.preview
                .capture(run.user_id, &request)
                .await?
                .plan(&request, Some(acquired))
        })
        .await;
        let plan = match plan {
            Ok(plan) => plan.map_err(|error| error.message),
            Err(_) => Err("Synchronization planning timed out".into()),
        };
        self.store.finish_plan(&run, plan).await?;
        Ok(true)
    }

    pub async fn schedule_next(&self) -> Result<bool, ApplicationError> {
        self.store.schedule_mapping_changes().await?;
        self.store.schedule_source_changes().await?;
        Ok(self.store.queue_due().await?)
    }
}

pub(super) fn invalid(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}
