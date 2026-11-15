use std::collections::BTreeMap;

use uuid::Uuid;

use super::{FindingKind, Preview, PreviewRequest, ProposedWrite, SyncService, WriteEffects};
use crate::{
    error::ApplicationError,
    models::{
        catalog::{Field, Item},
        sync::{Lock, Operation, RemovalSource, WriteOrigin},
    },
};

impl SyncService {
    pub(super) async fn removals(
        &self,
        user: Uuid,
        policy: Uuid,
        request: &PreviewRequest,
        locks: &BTreeMap<(Uuid, String), Vec<Lock>>,
        plan: &mut Preview,
    ) -> Result<(), ApplicationError> {
        let [source] = request.sources.as_slice() else {
            if request.rules.review_removals {
                plan.findings.note(
                    FindingKind::Safeguard,
                    None,
                    "Entry removal requires one authoritative source and a verified one-to-one match.",
                );
            }
            return Ok(());
        };
        if plan
            .evidence
            .as_ref()
            .is_none_or(|e| e.basis.iter().any(|b| b.incomplete || b.restore_pending))
        {
            return Ok(());
        }
        for &destination in &request.destinations {
            let rows = self.store.removals(policy, *source, destination).await?;
            if rows.is_empty() {
                continue;
            }
            let target = self.catalog.target(user, destination).await?;
            let profile = self.catalog.profile(&target).await?;
            for row in rows {
                let item = &row.destination;
                if !one_to_one(&row.source, item) || !row.previous.same_content(&row.source) {
                    continue;
                }
                let existing = locks.get(&(destination, item.key.clone()));
                let Some(state) = item.state.as_ref() else {
                    continue;
                };
                if !state.tracked {
                    if existing
                        .is_some_and(|locks| locks.iter().any(|l| l.value.field == Field::Tracking))
                    {
                        self.store
                            .confirm_untracked(*source, destination, &row)
                            .await?;
                    }
                    continue;
                }
                if !request.rules.review_removals {
                    continue;
                }
                if existing.is_some()
                    || state.revision.is_none()
                    || !profile.mutation.as_ref().is_some_and(|m| m.checks_revision)
                    || !profile.capabilities_for(item).is_some_and(|c| c.removable)
                    || plan
                        .writes
                        .iter()
                        .any(|w| w.destination == destination && w.item_key == item.key)
                {
                    plan.findings.item(
                        FindingKind::Safeguard,
                        destination,
                        item,
                        Some(
                            "Removal is unsupported, locked or conflicts with a proposed change."
                                .into(),
                        ),
                    );
                    continue;
                }
                plan.writes.push(ProposedWrite {
                    mutation: profile.mutation.clone(),
                    interpretation: item.interpretation(),
                    derived_status: false,
                    references: item.identity_roots(),
                    destination,
                    item_key: item.key.clone(),
                    title: item.title.clone(),
                    progress_counters: item.scaled_counters(&state.fields),
                    fields: vec![],
                    events: vec![],
                    contributors: Default::default(),
                    before: state.fields.clone(),
                    removal_source: Some(RemovalSource {
                        source: *source,
                        key: row.source.key,
                        revision: row.source_revision,
                    }),
                    guard_revision: Some(row.revision),
                    operation: Operation::Remove,
                    origin: WriteOrigin::Policy,
                    effects: WriteEffects::default(),
                    locks: vec![],
                });
            }
        }
        Ok(())
    }

    pub(super) async fn removal_current(
        &self,
        user: Uuid,
        source: &RemovalSource,
        destination: &Item,
    ) -> Result<bool, ApplicationError> {
        let target = self.catalog.target(user, source.source).await?;
        let profile = self.catalog.profile(&target).await?;
        let mut read = self
            .read_items(&target, Some(&profile), vec![source.key.clone()])
            .await?;
        let Some(Ok(item)) = read.remove(&source.key) else {
            return Ok(false);
        };
        self.catalog.store.record(&target, &item).await?;
        Ok(item.state.as_ref().is_some_and(|s| !s.tracked)
            && one_to_one(&item, destination)
            && self
                .catalog
                .store
                .versions(user, source.source, &source.key, None, 1)
                .await?
                .first()
                .is_some_and(|v| v.valid_from == source.revision))
    }
}

fn one_to_one(source: &Item, destination: &Item) -> bool {
    let mut source = source.references();
    let mut destination = destination.references();
    matches!((source.next(), destination.next()), (Some(a), Some(b)) if a == b)
        && source.next().is_none()
        && destination.next().is_none()
}
