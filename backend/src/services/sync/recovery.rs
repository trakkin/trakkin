mod comparison;

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::{
    ContentEvidence, FindingKind, Findings, Preview, ProposedWrite, SyncService, engine::invalid,
};
use crate::{
    error::ApplicationError,
    models::{
        catalog::{Field, FieldValue, Profile, SourceTarget},
        sync::{
            Lock, LockMode, Operation, PlanCoverage, Protection, RecoveryRequest, RecoveryTarget,
        },
    },
};

type Result<T> = std::result::Result<T, ApplicationError>;

struct Comparison<'a> {
    request: &'a RecoveryRequest,
    findings: Findings,
    writes: Vec<ProposedWrite>,
    compared: usize,
    unchanged: usize,
    destinations: BTreeSet<Uuid>,
    locks: BTreeMap<(Uuid, String), Vec<Lock>>,
}

impl SyncService {
    pub(super) async fn recovery_plan(
        &self,
        user: Uuid,
        request: &RecoveryRequest,
    ) -> Result<Preview> {
        let mut plan = Comparison {
            request,
            findings: Findings::default(),
            writes: vec![],
            compared: 0,
            unchanged: 0,
            destinations: BTreeSet::new(),
            locks: BTreeMap::new(),
        };
        match &request.target {
            RecoveryTarget::Item {
                source,
                key,
                revision,
                fields,
            } => {
                self.restore_item(user, *source, key, *revision, fields.as_ref(), &mut plan)
                    .await?;
            }
        }
        let mut evidence = self.protect(user, &mut plan).await?;
        evidence.coverage = Some(PlanCoverage {
            items: plan.compared,
        });
        if plan.unchanged > 0 {
            plan.findings.note(
                FindingKind::Safeguard,
                None,
                format!("{} entries already match the saved values.", plan.unchanged),
            );
        }
        if plan.writes.is_empty() && plan.compared == 0 {
            plan.findings.note(
                FindingKind::Safeguard,
                None,
                "No recoverable entries were found.",
            );
        }
        Ok(Preview {
            writes: plan.writes,
            findings: plan.findings,
            evidence: Some(evidence),
        })
    }

    async fn restore_item(
        &self,
        user: Uuid,
        source: Uuid,
        key: &str,
        revision: i64,
        fields: Option<&BTreeSet<Field>>,
        plan: &mut Comparison<'_>,
    ) -> Result<()> {
        let target = self.catalog.target(user, source).await?;
        let profile = self.catalog.profile(&target).await?;
        self.load_locks(plan, source).await?;
        if !self
            .refresh_items(&target, &profile, vec![key.to_owned()])
            .await?
            .contains(key)
        {
            return Err(invalid(
                "The provider could not verify this item. Its history is still available.",
            ));
        }
        let pair = self
            .catalog
            .store
            .item_change(user, source, key, revision)
            .await?;
        if let Some(fields) = fields
            && !pair
                .saved
                .state
                .as_ref()
                .is_some_and(|state| fields.iter().all(|field| state.value(field).is_some()))
        {
            return Err(invalid("Choose fields present in the saved version."));
        }
        plan.compare(source, &profile, &pair.saved, &pair.current, fields);
        Ok(())
    }

    async fn load_locks(&self, plan: &mut Comparison<'_>, source: Uuid) -> Result<()> {
        if plan.destinations.insert(source) {
            plan.locks
                .extend(self.store.destination_locks(&[source]).await?);
        }
        Ok(())
    }

    async fn refresh_items(
        &self,
        target: &SourceTarget,
        profile: &Profile,
        keys: Vec<String>,
    ) -> Result<BTreeSet<String>> {
        let items = self
            .read_items(target, Some(profile), keys)
            .await?
            .into_values()
            .filter_map(|v| v.ok())
            .collect::<Vec<_>>();
        self.catalog.store.record_batch(target, &items).await?;
        Ok(items.into_iter().map(|i| i.key).collect())
    }

    async fn protect(&self, user: Uuid, plan: &mut Comparison<'_>) -> Result<ContentEvidence> {
        let ids = plan.destinations.iter().copied().collect::<Vec<_>>();
        let mut evidence =
            ContentEvidence::from_basis(self.catalog.store.basis(user, &ids, &[]).await?);
        if evidence.basis.iter().any(|r| r.restore_pending) {
            return Err(invalid("Refresh the library before recovery."));
        }
        if plan.writes.is_empty() {
            return Ok(evidence);
        }
        let policies = self.store.policies(user).await?;
        for policy in policies.iter().filter(|p| p.draft.enabled) {
            if policy.draft.request.sources.iter().any(|s| ids.contains(s)) {
                plan.findings.note(
                    FindingKind::Safeguard,
                    None,
                    format!(
                        "{} reads a restored library. Review its next synchronization before propagating changes.",
                        policy.draft.name
                    ),
                );
            }
        }
        if matches!(plan.request.protection, Protection::None) {
            return Ok(evidence);
        }
        let temporary = matches!(plan.request.protection, Protection::UntilSourcesChange);
        let baselines = if temporary {
            let mut roots = BTreeMap::<_, Vec<_>>::new();
            for write in &plan.writes {
                roots
                    .entry(write.destination)
                    .or_default()
                    .extend(write.references.iter().cloned());
            }
            self.lock_baselines(user, &policies, &roots, &mut evidence)
                .await?
        } else {
            BTreeMap::new()
        };
        let mut fallback = false;
        for write in &mut plan.writes {
            let values = baselines.get(&(write.destination, write.item_key.clone()));
            let tracking = match write.operation {
                Operation::Create => Some(FieldValue::tracking(true)),
                Operation::Remove => Some(FieldValue::tracking(false)),
                Operation::Update | Operation::AppendEvent => None,
            };
            for value in write.fields.iter().cloned().chain(tracking) {
                let baseline = if !temporary {
                    None
                } else if value.field == Field::Tracking {
                    Some(FieldValue::tracking(write.operation == Operation::Remove))
                } else {
                    values.and_then(|v| v.get(&value.field)).cloned()
                };
                let mode = if baseline.is_some() {
                    LockMode::UntilSourcesChange
                } else {
                    fallback |= temporary;
                    LockMode::Permanent
                };
                write.locks.push(Lock {
                    item_key: write.item_key.clone(),
                    mode,
                    value,
                    baseline,
                });
            }
        }
        if fallback {
            plan.findings.note(
                FindingKind::Safeguard,
                None,
                "Fields without a single source value get permanent locks. Choose Do not lock to leave them unprotected.",
            );
        }
        Ok(evidence)
    }
}
