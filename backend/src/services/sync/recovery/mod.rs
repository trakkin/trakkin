mod comparison;

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use uuid::Uuid;

use super::{
    ContentEvidence, FindingKind, Findings, Plan, ProposedWrite, SyncService, engine::invalid,
};
use crate::{
    error::ApplicationError,
    models::{
        catalog::{Field, FieldValue, LibraryTarget, Profile},
        sync::{
            Lock, LockMode, Operation, PlanCoverage, Protection, RecoveryRequest, RecoveryTarget,
        },
    },
    storage::{catalog::ScanStatus, sync::UndoWrite},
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
    /// Titles an undone run touched, and whether removing the title undoes its episodes as well.
    titles: BTreeMap<(Uuid, String), bool>,
}

impl SyncService {
    pub(super) async fn recovery_plan(
        &self,
        user: Uuid,
        request: &RecoveryRequest,
    ) -> Result<Plan> {
        let mut plan = Comparison {
            request,
            findings: Findings::default(),
            writes: vec![],
            compared: 0,
            unchanged: 0,
            destinations: BTreeSet::new(),
            locks: BTreeMap::new(),
            titles: BTreeMap::new(),
        };
        match &request.target {
            RecoveryTarget::Run { id } => self.undo_run(user, *id, &mut plan).await?,
            RecoveryTarget::Item {
                library_id,
                key,
                revision,
                fields,
            } => {
                self.restore_item(
                    user,
                    *library_id,
                    key,
                    *revision,
                    fields.as_ref(),
                    &mut plan,
                )
                .await?;
            }
            RecoveryTarget::Library {
                library_id,
                checkpoint,
            } => {
                self.restore_library(user, *library_id, *checkpoint, &mut plan)
                    .await?;
            }
        }
        let mut evidence = self.protect(user, &mut plan).await?;
        evidence.coverage = Some(PlanCoverage {
            items: plan.compared,
            incremental: false,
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
        Ok(Plan {
            writes: plan.writes,
            findings: plan.findings,
            evidence: Some(evidence),
        })
    }

    async fn undo_run(&self, user: Uuid, run: Uuid, plan: &mut Comparison<'_>) -> Result<()> {
        let mut after = Uuid::nil();
        loop {
            let batch = self.store.undo_writes(user, run, after).await?;
            let Some(last) = batch.last() else {
                return Ok(());
            };
            after = last.id;
            let mut groups = BTreeMap::<Uuid, Vec<_>>::new();
            for write in batch {
                if write.outcome.as_deref() != Some("changed") {
                    plan.findings.note(
                        FindingKind::Safeguard,
                        Some(write.document.destination),
                        format!(
                            "{} \u{00b7} Trakkin can't confirm that it made this change, so there is nothing to undo.",
                            write.document.title
                        ),
                    );
                    continue;
                }
                groups
                    .entry(write.document.destination)
                    .or_default()
                    .push(write);
            }
            for (library_id, writes) in groups {
                self.undo_batch(user, run, library_id, &writes, plan)
                    .await?;
            }
        }
    }

    async fn undo_batch(
        &self,
        user: Uuid,
        run: Uuid,
        library_id: Uuid,
        writes: &[UndoWrite],
        plan: &mut Comparison<'_>,
    ) -> Result<()> {
        let Ok(target) = self.catalog.target(user, library_id).await else {
            plan.findings.note(
                FindingKind::DestinationUnavailable,
                Some(library_id),
                "Reconnect the original library to undo changes there.",
            );
            return Ok(());
        };
        let Ok(profile) = self.catalog.profile(&target).await else {
            plan.findings.note(
                FindingKind::DestinationUnavailable,
                Some(library_id),
                "The original provider is unavailable.",
            );
            return Ok(());
        };
        self.load_locks(plan, library_id).await?;
        let mut starts = BTreeMap::<&str, i64>::new();
        for write in writes {
            let revision = write
                .before_revision
                .ok_or_else(|| invalid("Missing dispatch evidence"))?;
            starts
                .entry(&write.document.item_key)
                .and_modify(|first| *first = (*first).min(revision))
                .or_insert(revision);
        }
        let keys = starts.keys().map(|key| (*key).to_owned()).collect();
        let refreshed = self.refresh_items(&target, &profile, keys).await?;
        let history = self
            .catalog
            .store
            .versions_since(user, library_id, &starts)
            .await?;
        let mut titles = BTreeMap::<&str, i64>::new();
        if plan.request.include_removals {
            for write in writes
                .iter()
                .filter(|write| write.document.operation == Operation::Create)
            {
                let key = write.document.item_key.as_str();
                if let Some(title) = history
                    .get(key)
                    .and_then(|versions| versions.last()?.document.parent.as_deref())
                {
                    titles
                        .entry(title)
                        .and_modify(|first| *first = (*first).min(starts[key]))
                        .or_insert(starts[key]);
                }
            }
            titles.retain(|title, _| !plan.titles.contains_key(&(library_id, (*title).to_owned())));
            self.undo_titles(user, run, &target, &profile, &titles, plan)
                .await?;
        }
        for write in writes {
            let key = &write.document.item_key;
            if history
                .get(key)
                .and_then(|versions| versions.last()?.document.parent.clone())
                .is_some_and(|title| plan.titles.get(&(library_id, title)) == Some(&true))
            {
                continue;
            }
            if !refreshed.contains(key) {
                plan.findings.note(
                    FindingKind::LookupFailed,
                    Some(library_id),
                    format!(
                        "{} \u{00b7} Cannot verify current state",
                        write.document.title
                    ),
                );
                continue;
            }
            plan.undo_item(&profile, write, history.get(key).map_or(&[], Vec::as_slice));
        }
        Ok(())
    }

    /// Adding an episode can add its show, which a provider may only remove as a whole.
    async fn undo_titles(
        &self,
        user: Uuid,
        run: Uuid,
        target: &LibraryTarget,
        profile: &Profile,
        starts: &BTreeMap<&str, i64>,
        plan: &mut Comparison<'_>,
    ) -> Result<()> {
        if starts.is_empty() {
            return Ok(());
        }
        let store = &self.catalog.store;
        let keys = starts.keys().map(|key| (*key).to_owned()).collect();
        let refreshed = self.refresh_items(target, profile, keys).await?;
        let history = store.versions_from(user, target.id, starts).await?;
        let titles = starts.keys().copied().collect::<Vec<_>>();
        let used = store.watched_outside(target.id, run, &titles).await?;
        for (&title, &start) in starts {
            let versions = history.get(title).map_or(&[][..], Vec::as_slice);
            let removes = refreshed.contains(title)
                && !used.contains(title)
                && plan.remove_added(profile, target.id, start, versions);
            plan.titles.insert((target.id, title.to_owned()), removes);
        }
        Ok(())
    }

    async fn restore_item(
        &self,
        user: Uuid,
        library_id: Uuid,
        key: &str,
        revision: i64,
        fields: Option<&BTreeSet<Field>>,
        plan: &mut Comparison<'_>,
    ) -> Result<()> {
        let target = self.catalog.target(user, library_id).await?;
        let profile = self.catalog.profile(&target).await?;
        self.load_locks(plan, library_id).await?;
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
            .item_change(user, library_id, key, revision)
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
        plan.compare(library_id, &profile, &pair.saved, &pair.current, fields);
        Ok(())
    }

    async fn restore_library(
        &self,
        user: Uuid,
        library_id: Uuid,
        checkpoint: Uuid,
        plan: &mut Comparison<'_>,
    ) -> Result<()> {
        let store = &self.catalog.store;
        let revision = store
            .checkpoint_revision(user, library_id, checkpoint)
            .await?;
        self.reconcile(user, library_id).await?;
        let target = self.catalog.target(user, library_id).await?;
        let profile = self.catalog.profile(&target).await?;
        self.load_locks(plan, library_id).await?;
        let counts = store.checkpoint_counts(user, library_id, revision).await?;
        plan.unchanged += counts.unchanged as usize;
        plan.compared += counts.unchanged as usize;
        if counts.unknown > 0 {
            plan.findings.note(
                FindingKind::Safeguard,
                Some(library_id),
                format!("{} current entries have no confirmed membership at the checkpoint. They will stay in the library.", counts.unknown),
            );
        }
        let mut after = String::new();
        loop {
            let page = store
                .checkpoint_changes(user, library_id, revision, &after, 256)
                .await?;
            let Some(last) = page.last() else { break };
            after.clone_from(&last.saved.key);
            for pair in page {
                plan.compare(library_id, &profile, &pair.saved, &pair.current, None);
            }
        }
        store
            .checkpoint_revision(user, library_id, checkpoint)
            .await?;
        Ok(())
    }

    async fn reconcile(&self, user: Uuid, library_id: Uuid) -> Result<()> {
        let store = &self.catalog.store;
        let queued = store.queue(user, library_id).await?;
        if let Some(scan) = store.claim_scan(Some(queued.id)).await? {
            let result = tokio::time::timeout(Duration::from_secs(225), self.catalog.scan(&scan))
                .await
                .unwrap_or_else(|_| {
                    Err(invalid("Library scan timed out. No changes were proposed."))
                });
            if let Err(error) = result {
                store.fail(scan.id, &error).await?;
                return Err(error);
            }
        }
        loop {
            let current = store
                .latest(user, library_id)
                .await?
                .ok_or_else(|| invalid("Refresh the library before restoring"))?;
            match current.status {
                ScanStatus::Queued | ScanStatus::Running => {
                    tokio::time::sleep(Duration::from_millis(250)).await
                }
                ScanStatus::Complete => return Ok(()),
                _ => {
                    return Err(invalid(
                        "A complete library scan is required to restore this checkpoint.",
                    ));
                }
            }
        }
    }

    async fn load_locks(&self, plan: &mut Comparison<'_>, library_id: Uuid) -> Result<()> {
        if plan.destinations.insert(library_id) {
            plan.locks
                .extend(self.store.destination_locks(&[library_id]).await?);
        }
        Ok(())
    }

    async fn refresh_items(
        &self,
        target: &LibraryTarget,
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
            if policy.draft.route.sources.iter().any(|s| ids.contains(s)) {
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
