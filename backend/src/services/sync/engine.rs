use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use serde::Deserialize;
use uuid::Uuid;

use super::{
    Policy, PolicyDraft, Preview, PreviewRequest, PreviewService, ProposedWrite, WriteEffects,
    planner, policy::validate_request,
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::{
        catalog::{Field, FieldValue, Item},
        sync::{Operation, WriteOrigin},
    },
    services::catalog::CatalogService,
    storage::{
        mappings::MappingStore,
        sync::{Lock, LockMode, RunDetail, SyncStore},
    },
};

#[derive(Clone)]
pub struct SyncService {
    pub preview: PreviewService,
    pub catalog: CatalogService,
    pub store: SyncStore,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Edit {
    pub fields: Vec<FieldValue>,
    pub lock: Option<LockMode>,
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
        let locks = self.store.destination_locks(&request.destinations).await?;
        self.preview.with_locks(user_id, request, &locks).await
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
            if let Some(request) = &run.recovery {
                return self.recovery_plan(run.user_id, request).await;
            }
            let id = run
                .policy_id
                .ok_or_else(|| invalid("the policy was removed"))?;
            let policy = self.store.policy(run.user_id, id).await?;
            if policy.revision != run.policy_revision {
                return Err(invalid("the policy changed before planning"));
            }
            let mut request = policy.draft.request;
            let mut acquired = self.preview.acquire(run.user_id, &mut request).await?;
            let locks = self.store.destination_locks(&request.destinations).await?;
            let previous = if locks.is_empty()
                && acquired.unavailable.is_empty()
                && !request.rules.create_entries
                && !request
                    .selections
                    .iter()
                    .any(|s| s.data == super::Selection::History)
            {
                self.store.planning_baseline(&run).await?
            } else {
                None
            };
            let mut preview = self
                .preview
                .acquire_items(run.user_id, &request, previous.as_ref(), &mut acquired)
                .await?
                .plan(&request, &locks, Some(acquired))?;
            if policy.draft.enabled && (request.rules.review_removals || !locks.is_empty()) {
                self.removals(run.user_id, id, &request, &locks, &mut preview)
                    .await?;
            }
            Ok(preview)
        })
        .await;
        let plan = match plan {
            Ok(plan) => plan.map_err(|error| error.message),
            Err(_) => Err("Synchronization planning timed out".into()),
        };
        self.store.finish_plan(&run, plan).await?;
        Ok(true)
    }

    pub async fn edit(
        &self,
        user_id: Uuid,
        source: Uuid,
        key: &str,
        mut edit: Edit,
    ) -> Result<RunDetail, ApplicationError> {
        let target = self.catalog.target(user_id, source).await?;
        let profile = self.catalog.profile(&target).await?;
        let mut evidence = super::edit_evidence(&self.catalog.store, user_id, source).await?;
        if evidence.basis[0].profile.as_ref() != Some(&profile.fingerprint()) {
            return Err(invalid("Provider profile changed during edit"));
        }
        let item = self.catalog.store.item(user_id, source, key).await?;
        let capabilities = profile
            .capabilities_for(&item)
            .ok_or_else(|| invalid("The provider does not advertise this capability profile"))?;
        let mut keys = BTreeSet::new();
        if edit.fields.is_empty()
            || edit.fields.len() > 20
            || edit
                .fields
                .iter()
                .any(|field| field.changed_at.is_some() || !keys.insert(&field.field))
        {
            return Err(invalid("supply distinct, undated edit fields"));
        }
        if keys.contains(&Field::Rating)
            && capabilities.rating_scale() != item.rating_scale.as_ref()
        {
            return Err(invalid(
                "Rating scale changed; refresh this item before editing",
            ));
        }
        for field in &mut edit.fields {
            if let Some(crate::models::catalog::ItemValue::Rating(value)) = &mut field.value {
                let scale = item
                    .rating_scale
                    .as_ref()
                    .ok_or_else(|| invalid("rating scale unavailable"))?;
                *value = scale
                    .convert(value, scale)
                    .ok_or_else(|| invalid("rating is not representable on this scale"))?;
            }
        }
        if profile.maximum_writes == 0
            || !item.state.as_ref().is_some_and(|s| s.tracked)
            || edit
                .fields
                .iter()
                .any(|field| !capabilities.can_write(field))
        {
            return Err(invalid(
                "The provider cannot apply these fields to this entry",
            ));
        }
        validate_fields(&item, &edit.fields)?;
        let effects = WriteEffects::for_fields(Some(&profile), &edit.fields, false);
        if effects.blocked_by_lock(&self.store.locks(source, key).await?, &edit.fields, true) {
            return Err(invalid("The edit affects another locked field"));
        }
        let mut locks = Vec::new();
        if let Some(mode) = edit.lock {
            let baselines = self
                .catalog_baselines(user_id, source, &item, mode, &mut evidence)
                .await?;
            for value in &edit.fields {
                let baseline = baseline(&baselines, mode, &value.field)?;
                locks.push(Lock {
                    item_key: key.into(),
                    mode,
                    value: value.clone(),
                    baseline,
                });
            }
        }
        let before = effects.before(&item, &edit.fields);
        let write = ProposedWrite {
            mutation: profile.mutation,
            interpretation: item.interpretation(),
            derived_status: false,
            references: item.identity_roots(),
            destination: source,
            item_key: key.into(),
            progress_counters: item.scaled_counters(&edit.fields),
            title: item.title,
            fields: edit.fields,
            events: Vec::new(),
            contributors: BTreeSet::new(),
            before,
            removal_source: None,
            guard_revision: None,
            operation: Operation::Update,
            origin: WriteOrigin::Edit,
            effects,
            locks,
        };
        Ok(self.store.create_edit(user_id, write, evidence).await?)
    }

    async fn catalog_baselines(
        &self,
        user_id: Uuid,
        source: Uuid,
        item: &Item,
        mode: LockMode,
        evidence: &mut super::ContentEvidence,
    ) -> Result<BTreeMap<Field, FieldValue>, ApplicationError> {
        if matches!(mode, LockMode::Permanent) {
            return Ok(BTreeMap::new());
        }
        let policies = self.store.policies(user_id).await?;
        let roots = BTreeMap::from([(source, item.address_roots().into_iter().collect())]);
        let mut values = self
            .lock_baselines(user_id, &policies, &roots, evidence)
            .await?;
        Ok(values
            .remove(&(source, item.key.clone()))
            .unwrap_or_default())
    }

    pub async fn put_lock(
        &self,
        user_id: Uuid,
        source: Uuid,
        key: &str,
        mode: LockMode,
        field: Field,
    ) -> Result<Lock, ApplicationError> {
        let mut evidence = super::edit_evidence(&self.catalog.store, user_id, source).await?;
        let item = self.catalog.store.item(user_id, source, key).await?;
        let mut value = item
            .state
            .iter()
            .flat_map(|state| &state.fields)
            .find(|value| value.field == field)
            .cloned()
            .ok_or_else(|| invalid("only an observed field can be locked"))?;
        value.changed_at = None;
        let baselines = self
            .catalog_baselines(user_id, source, &item, mode, &mut evidence)
            .await?;
        let baseline = baseline(&baselines, mode, &field)?;
        let lock = Lock {
            item_key: key.into(),
            mode,
            value,
            baseline,
        };
        self.store.lock(user_id, source, &lock, &evidence).await?;
        Ok(lock)
    }

    pub async fn schedule_next(&self) -> Result<bool, ApplicationError> {
        self.store.schedule_mapping_changes().await?;
        self.store.schedule_source_changes().await?;
        Ok(self.store.queue_due().await?)
    }
}

fn baseline(
    values: &BTreeMap<Field, FieldValue>,
    mode: LockMode,
    field: &Field,
) -> Result<Option<FieldValue>, ApplicationError> {
    match mode {
        LockMode::Permanent => Ok(None),
        LockMode::UntilSourcesChange => values.get(field).cloned().map(Some).ok_or_else(|| {
            invalid("Trakkin couldn't determine a single source value for this field. Choose a permanent lock.")
        }),
    }
}

pub(super) fn validate_fields(item: &Item, fields: &[FieldValue]) -> Result<(), ApplicationError> {
    use crate::models::catalog::ItemValue as Value;
    for entry in fields {
        let valid = match (&entry.field, &entry.value) {
            (Field::Membership { .. }, Some(Value::Flag(_))) => true,
            (Field::Membership { .. }, _) => false,
            (Field::Note, Some(Value::Text(text))) => !text.is_empty() && !text.contains('\0'),
            (_, None)
            | (Field::Rating, Some(Value::Rating(_)))
            | (Field::Completed, Some(Value::Flag(_)))
            | (Field::Status, Some(Value::Status(_)))
            | (Field::Completions, Some(Value::Count(_))) => true,
            (Field::Progress { axis }, Some(Value::Count(count))) => item
                .extents
                .iter()
                .all(|extent| extent.axis != *axis || !extent.complete || *count <= extent.count),
            (Field::Started | Field::Finished, Some(Value::Date(value))) => time::Date::parse(
                value,
                time::macros::format_description!("[year]-[month]-[day]"),
            )
            .is_ok(),
            (Field::Started | Field::Finished, Some(Value::Instant(value))) => {
                time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(*value) * 1_000_000)
                    .is_ok()
            }
            _ => false,
        };
        if !valid {
            return Err(invalid("Edited value does not match the field"));
        }
    }
    if !planner::dates_valid(item, fields.iter()) {
        return Err(invalid("The finish date precedes the start date"));
    }
    Ok(())
}

pub(super) fn invalid(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}
