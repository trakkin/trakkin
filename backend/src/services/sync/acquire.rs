use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::{
    SyncRequest, SyncService,
    coverage::{Coverage, Graph},
    fields,
};
use crate::{
    error::{ApplicationError, IntoApplicationError},
    models::catalog::{Item, Profile},
    services::catalog::provider_error,
};

pub(super) fn required(
    request: &SyncRequest,
    graph: &Graph,
    items: &[(Uuid, Item)],
    profiles: &BTreeMap<Uuid, Profile>,
) -> Result<BTreeMap<Uuid, Vec<String>>, ApplicationError> {
    let mut coverage = Coverage::default();
    let mut observations = fields::Observations::default();
    for (source, item) in items {
        if request.sources.contains(source) {
            coverage.observe(item, *source, false)?;
            observations.insert(graph, item, *source);
        }
    }
    graph.propagate(&mut coverage, false, true)?;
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
        let missing = reachable
            .iter()
            .copied()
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

impl SyncService {
    // Finds what the destinations know but don't track yet.
    pub(super) async fn acquire(
        &self,
        request: &SyncRequest,
    ) -> Result<BTreeSet<(Uuid, String)>, ApplicationError> {
        for &id in request.sources.iter().chain(&request.destinations) {
            let target = self.catalog.target(id).await?;
            self.catalog.profile(&target).await?;
        }
        let input = self.capture(request).await?;
        let mut refreshed = BTreeSet::new();
        for (destination, references) in input.required(request)? {
            let profile = &input.snapshot.profiles[&destination];
            let keys = self.lookup(destination, profile, references).await?;
            refreshed.extend(keys.into_iter().map(|key| (destination, key)));
        }
        Ok(refreshed)
    }

    async fn lookup(
        &self,
        destination: Uuid,
        profile: &Profile,
        references: Vec<String>,
    ) -> Result<BTreeSet<String>, ApplicationError> {
        let target = self.catalog.target(destination).await?;
        let mut found = BTreeMap::new();
        for batch in references.chunks(4) {
            let results = self
                .catalog
                .gateway
                .lookup(&target, batch.to_vec())
                .await
                .map_err(provider_error)?;
            for result in results {
                let items = result
                    .outcome
                    .map_err(IntoApplicationError::into_application_error)?;
                for mut item in items {
                    profile.apply_to(&mut item);
                    found.entry(item.key.clone()).or_insert(item);
                }
            }
        }
        for item in found.values() {
            self.catalog.store.record(&target, item).await?;
        }
        Ok(found.into_keys().collect())
    }
}
