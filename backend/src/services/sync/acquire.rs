use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::{
    SyncService,
    coverage::{Coverage, Graph},
};
use crate::{
    error::{ApplicationError, IntoApplicationError},
    models::{
        catalog::{Item, Profile},
        sync::Route,
    },
    services::catalog::provider_error,
};

pub(super) fn required(
    route: Route,
    graph: &Graph,
    items: &[(Uuid, Item)],
    profile: &Profile,
) -> Result<Vec<String>, ApplicationError> {
    let mut coverage = Coverage::default();
    for (id, item) in items {
        if *id == route.source {
            coverage.observe(item, *id)?;
        }
    }
    graph.propagate(&mut coverage)?;
    let tracked = items
        .iter()
        .filter(|(id, item)| {
            *id == route.destination && item.state.as_ref().is_none_or(|s| s.tracked)
        })
        .flat_map(|(_, item)| item.references())
        .collect::<BTreeSet<_>>();
    let missing = coverage
        .references()
        .filter(|reference| {
            !tracked.contains(reference)
                && reference
                    .split_once("://")
                    .is_some_and(|(ns, _)| profile.acquires(ns))
        })
        .collect::<BTreeSet<_>>();
    Ok(missing.into_iter().map(str::to_owned).collect())
}

impl SyncService {
    // Finds what the destination knows but doesn't track yet.
    pub(super) async fn acquire(&self, route: Route) -> Result<BTreeSet<String>, ApplicationError> {
        let source = self.catalog.target(route.source).await?;
        self.catalog.profile(&source).await?;
        let target = self.catalog.target(route.destination).await?;
        let profile = self.catalog.profile(&target).await?;
        let references = self.capture(route).await?.required(route)?;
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
