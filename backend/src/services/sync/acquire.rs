use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::{
    FindingKind, Findings, PreviewRequest, PreviewService,
    coverage::{Coverage, Graph},
    fields,
};
use crate::{
    error::ApplicationError,
    models::catalog::{Item, Profile},
    services::catalog::CatalogService,
};

#[derive(Default)]
pub(super) struct Acquisition {
    pub unavailable: BTreeSet<Uuid>,
    pub refreshed: BTreeSet<(Uuid, String)>,
    pub findings: Findings,
}

pub(super) fn required(
    request: &PreviewRequest,
    graph: &Graph,
    items: &[(Uuid, Item)],
    profiles: &BTreeMap<Uuid, Profile>,
) -> Result<BTreeMap<Uuid, Vec<String>>, ApplicationError> {
    if !request.rules.create_entries {
        return Ok(BTreeMap::new());
    }
    let all_items = request
        .selections
        .iter()
        .any(|selection| selection.data.can_create_entry());
    let mut coverage = Coverage::default();
    let mut observations = fields::Observations::default();
    if all_items {
        for (source, item) in items {
            if request.sources.contains(source) {
                coverage.observe(item, *source, false)?;
                observations.insert(graph, item, *source);
            }
        }
        graph.propagate(&mut coverage, false, true)?;
    }
    let reachable = coverage
        .references()
        .chain(observations.references())
        .collect::<BTreeSet<_>>();
    let mut required = BTreeMap::new();
    for &destination in &request.destinations {
        let Some(profile) = profiles.get(&destination) else {
            continue;
        };
        let tracked = items
            .iter()
            .filter(|(id, item)| {
                *id == destination && item.state.as_ref().is_none_or(|s| s.tracked)
            })
            .flat_map(|(_, item)| item.references())
            .collect::<BTreeSet<_>>();
        let mut additions = fields::Observations::default();
        if !all_items {
            for (source, item) in items {
                let Some(state) = &item.state else { continue };
                if request.memberships.iter().any(|route| {
                    route.destination == destination
                        && state
                            .fields
                            .iter()
                            .any(|value| route.includes(*source, value))
                }) {
                    additions.insert(graph, item, *source);
                }
            }
        }
        let missing = reachable
            .iter()
            .copied()
            .chain(additions.references())
            .filter(|reference| {
                !tracked.contains(reference)
                    && reference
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
        if request.rules.create_entries {
            let input = self.capture(user_id, request, None).await?;
            for (destination, refs) in input.required(request)? {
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
        Ok(acquired)
    }
}

impl Acquisition {
    async fn lookup(
        &mut self,
        catalog: &CatalogService,
        user_id: Uuid,
        destination: Uuid,
        profile: &Profile,
        refs: Vec<String>,
    ) -> Result<(), ApplicationError> {
        let target = catalog.target(user_id, destination).await?;
        let mut refreshed = BTreeMap::new();
        let mut disputed = BTreeSet::new();
        for batch in refs.chunks(4) {
            let results = match catalog.gateway.lookup(&target, batch.to_vec()).await {
                Ok(results) => results,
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
                match result.outcome {
                    Ok(observations) => {
                        for mut item in observations {
                            profile.apply_to(&mut item);
                            if !batch.contains(&result.reference)
                                || !item.references().any(|r| r == result.reference)
                                || refreshed.get(&item.key).is_some_and(|old| old != &item)
                            {
                                disputed.insert(item.key.clone());
                            }
                            refreshed.insert(item.key.clone(), item);
                        }
                    }
                    Err(failure) => self.findings.note(
                        FindingKind::LookupFailed,
                        Some(destination),
                        format!(
                            "{}: {} ({:?})",
                            result.reference, failure.code, failure.retry
                        ),
                    ),
                }
            }
        }
        for key in disputed {
            refreshed.remove(&key);
            self.findings.note(
                FindingKind::LookupFailed,
                Some(destination),
                format!("Conflicting or unrelated snapshots of {key}."),
            );
        }
        for (key, item) in refreshed {
            catalog.store.record(&target, &item).await?;
            self.refreshed.insert((destination, key));
        }
        Ok(())
    }
}
