use std::collections::{BTreeMap, BTreeSet};

use trakkin_provider_sdk::library::{ClientError, FailureKind};
use uuid::Uuid;

use super::{
    ContentEvidence, FindingKind, Findings, PreviewRequest, PreviewService, Selection,
    coverage::{Coverage, Graph, address_unit, item_units},
    fields,
    preview::Inputs,
};
use crate::{
    adapters::provider::library::Error as GatewayError,
    error::ApplicationError,
    models::catalog::{CatalogEvent, Field, Item, ItemValue, Moment, Profile},
    services::catalog::CatalogService,
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum LookupStatus {
    Pending,
    Complete,
    Failed,
}

pub(super) type Lookups = BTreeMap<Uuid, BTreeMap<String, LookupStatus>>;

#[derive(Default)]
pub(super) struct Acquisition {
    pub unavailable: BTreeSet<Uuid>,
    pub lookups: Lookups,
    refreshed: BTreeMap<(Uuid, String), Item>,
    disputed: BTreeSet<(Uuid, String)>,
    pub findings: Findings,
}

fn has_fields(request: &PreviewRequest, source: Uuid, destination: Uuid, item: &Item) -> bool {
    item.state.as_ref().is_some_and(|state| {
        state.tracked
            && state.fields.iter().any(|value| {
                value.value.is_some()
                    && request.selections.iter().any(|selected| {
                        selected.data.can_create_entry()
                            && fields::scalar_fields(selected.data).contains(&value.field)
                    })
                    || request.memberships.iter().any(|route| {
                        route.destination == destination && route.includes(source, value)
                    })
            })
    })
}

pub(super) fn eligible(
    request: &PreviewRequest,
    source: Uuid,
    destination: Uuid,
    item: &Item,
) -> bool {
    has_fields(request, source, destination, item)
        || request
            .selections
            .iter()
            .any(|s| matches!(s.data, Selection::Progress | Selection::History))
            && item.state.as_ref().is_some_and(|state| {
                state.tracked
                    && state.fields.iter().any(|value| {
                        matches!(
                            (&value.field, &value.value),
                            (Field::Completed, Some(ItemValue::Flag(true)))
                                | (Field::Progress { .. }, Some(ItemValue::Count(1..)))
                        )
                    })
            })
}

pub(super) fn required(
    request: &PreviewRequest,
    graph: &Graph,
    items: &[(Uuid, Item)],
    profiles: &BTreeMap<Uuid, Profile>,
    events: &[(Uuid, CatalogEvent)],
) -> Result<BTreeMap<Uuid, Vec<String>>, ApplicationError> {
    if !request.rules.create_entries {
        return Ok(BTreeMap::new());
    }
    let progress = request
        .selections
        .iter()
        .any(|s| s.data == Selection::Progress);
    let plays = events
        .iter()
        .filter(|(_, record)| matches!(record.event.time, Moment::Instant(_)))
        .filter_map(|(id, record)| Some((*id, record.event.item.as_deref()?)))
        .collect::<BTreeSet<_>>();
    let mut required = BTreeMap::new();
    for &destination in &request.destinations {
        let Some(profile) = profiles.get(&destination) else {
            continue;
        };
        let mut coverage = Coverage::default();
        let mut observations = fields::Observations::default();
        for (source, item) in items {
            if !request.sources.contains(source) || item.blocked.contains(&destination) {
                continue;
            }
            if progress {
                coverage.observe(item, *source, destination, false)?;
            }
            if has_fields(request, *source, destination, item)
                || plays.contains(&(*source, item.key.as_str()))
            {
                observations.insert(graph, item, *source, destination);
            }
        }
        graph.propagate(&mut coverage, false, true)?;
        // A tracked parent alone says nothing about a particular position under it.
        let mut tracked = BTreeSet::new();
        let mut counters = BTreeSet::new();
        for (id, item) in items {
            if *id == destination && item.state.as_ref().is_none_or(|s| s.tracked) {
                tracked.extend(
                    item_units(item)
                        .into_iter()
                        .map(|unit| (unit.domain, unit.lower)),
                );
                counters.extend(item.counters().filter_map(|counter| counter.domain()));
            }
        }
        let missing = coverage
            .missing(&tracked, &counters)
            .chain(observations.missing(&tracked))
            .filter(|reference| {
                reference
                    .split_once("://")
                    .is_some_and(|(ns, _)| profile.acquires(ns))
            })
            .collect::<BTreeSet<_>>();
        if !missing.is_empty() {
            required.insert(
                destination,
                missing.into_iter().map(str::to_owned).collect(),
            );
        }
    }
    Ok(required)
}

// A lookup can return exact positions under the requested reference. An alternate
// identifier alone cannot establish that a result belongs to that reference.
pub(super) fn lookup_roots(item: &Item) -> impl Iterator<Item = String> {
    item.addresses
        .iter()
        .filter_map(address_unit)
        .map(|unit| unit.domain.root().to_string())
}

impl PreviewService {
    pub(super) async fn acquire(
        &self,
        user_id: Uuid,
        request: &mut PreviewRequest,
    ) -> Result<Acquisition, ApplicationError> {
        let mut acquired = Acquisition::default();
        for &id in request.sources.iter().chain(&request.destinations) {
            let profile = async {
                let target = self.catalog.target(user_id, id).await?;
                self.catalog.profile(&target).await
            }
            .await;
            if let Err(error) = profile {
                if request.sources.contains(&id) {
                    return Err(error);
                }
                acquired.unavailable.insert(id);
                acquired.findings.note(
                    FindingKind::DestinationUnavailable,
                    Some(id),
                    error.message,
                );
            }
        }
        request
            .destinations
            .retain(|id| !acquired.unavailable.contains(id));
        request
            .memberships
            .retain(|route| !acquired.unavailable.contains(&route.destination));
        if request.destinations.is_empty() {
            return Err(crate::storage::catalog::Error::Unavailable.into());
        }
        Ok(acquired)
    }

    pub(super) async fn acquire_items(
        &self,
        user_id: Uuid,
        request: &PreviewRequest,
        previous: Option<&ContentEvidence>,
        acquired: &mut Acquisition,
    ) -> Result<Inputs, ApplicationError> {
        // Re-evaluate exact matches after each round. One lookup can satisfy many positions.
        loop {
            let input = self
                .capture(user_id, request, previous, Some(acquired))
                .await?;
            let mut pending = input.required(request)?;
            for (destination, refs) in &mut pending {
                if let Some(attempted) = acquired.lookups.get(destination) {
                    refs.retain(|reference| !attempted.contains_key(reference));
                }
            }
            pending.retain(|_, refs| !refs.is_empty());
            if pending.is_empty() {
                return Ok(input);
            }
            for (destination, refs) in pending {
                acquired
                    .lookup(
                        &self.catalog,
                        user_id,
                        destination,
                        &input.snapshot.profiles[&destination],
                        refs,
                    )
                    .await?;
            }
        }
    }
}

impl Acquisition {
    pub fn includes(&self, destination: Uuid, item: &Item) -> bool {
        let key = (destination, item.key.clone());
        !self.disputed.contains(&key)
            && (item.state.as_ref().is_none_or(|s| s.tracked) || self.refreshed.contains_key(&key))
    }

    async fn lookup(
        &mut self,
        catalog: &CatalogService,
        user_id: Uuid,
        destination: Uuid,
        profile: &Profile,
        refs: Vec<String>,
    ) -> Result<(), ApplicationError> {
        let target = catalog.target(user_id, destination).await?;
        let attempted = self.lookups.entry(destination).or_default();
        let mut refreshed = BTreeMap::new();
        for batch in refs.chunks(4) {
            // Only a complete response or explicit lack of support permits fallback.
            for reference in batch {
                attempted.insert(reference.clone(), LookupStatus::Failed);
            }
            let results = match catalog.gateway.lookup(&target, batch.to_vec()).await {
                Ok(results) => results,
                Err(GatewayError::Call(ClientError::Provider(failure)))
                    if failure.kind == FailureKind::Unsupported =>
                {
                    for reference in batch {
                        attempted.insert(reference.clone(), LookupStatus::Complete);
                    }
                    continue;
                }
                Err(error) => {
                    self.findings.note(
                        FindingKind::LookupFailed,
                        Some(destination),
                        error.to_string(),
                    );
                    continue;
                }
            };
            for result in results {
                let reference = result.reference;
                let observations = match result.outcome {
                    Ok(items) => items,
                    Err(failure) if failure.kind == FailureKind::Unsupported => Vec::new(),
                    Err(failure) => {
                        self.findings.note(
                            FindingKind::LookupFailed,
                            Some(destination),
                            format!("{}: {} ({:?})", reference, failure.code, failure.retry),
                        );
                        continue;
                    }
                };
                if !batch.contains(&reference) {
                    return Err(ApplicationError::internal("Unexpected lookup reference"));
                }
                attempted.insert(reference.clone(), LookupStatus::Complete);
                for mut item in observations {
                    profile.apply_to(&mut item);
                    let key = (destination, item.key.clone());
                    let prior = refreshed.get(&key).or_else(|| self.refreshed.get(&key));
                    if !lookup_roots(&item).any(|r| r == reference)
                        || prior.is_some_and(|old| old != &item)
                        || self.disputed.contains(&key)
                    {
                        attempted.insert(reference.clone(), LookupStatus::Failed);
                        for root in prior.into_iter().flat_map(lookup_roots) {
                            attempted.insert(root, LookupStatus::Failed);
                        }
                        if self.disputed.insert(key) {
                            self.findings.note(
                                FindingKind::LookupFailed,
                                Some(destination),
                                format!("Conflicting or unrelated snapshots of {}.", item.key),
                            );
                        }
                    } else if prior.is_none() {
                        refreshed.insert(key, item);
                    }
                }
            }
        }
        for (key, item) in refreshed {
            if !self.disputed.contains(&key) {
                catalog.store.record(&target, &item).await?;
                self.refreshed.insert(key, item);
            }
        }
        Ok(())
    }
}
