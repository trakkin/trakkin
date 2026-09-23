use std::{collections::BTreeSet, sync::Arc};

use uuid::Uuid;

use super::{
    Plan, SyncService, acquire,
    coverage::Graph,
    planner::{build_graph, plan},
};
use crate::{
    error::ApplicationError,
    models::{
        catalog::{Item, Profile},
        sync::Route,
    },
    storage::{
        catalog::{Error, Snapshot},
        mappings::ContentMappings,
    },
};

pub(super) struct Inputs {
    items: Vec<(Uuid, Item)>,
    destination: Profile,
    graph: Graph,
}

impl SyncService {
    pub(super) async fn capture(&self, route: Route) -> Result<Inputs, ApplicationError> {
        let snapshot = self
            .catalog
            .store
            .capture(&[route.source, route.destination])
            .await?;
        let roots: BTreeSet<_> = snapshot
            .items
            .iter()
            .flat_map(|(_, item)| item.address_roots())
            .collect();
        let mappings = self
            .mappings
            .resolve_content(&Vec::from_iter(roots))
            .await?;
        Inputs::new(route, snapshot, mappings)
    }
}

impl Inputs {
    fn new(
        route: Route,
        snapshot: Snapshot,
        mappings: ContentMappings,
    ) -> Result<Self, ApplicationError> {
        let Snapshot {
            mut items,
            mut profiles,
        } = snapshot;
        let mut profile = |id| profiles.remove(&id).ok_or(Error::Unavailable);
        interpret(route.source, &mut items, &profile(route.source)?);
        for message in mappings.diagnostics {
            tracing::warn!(%message, "a mapping was left out");
        }
        Ok(Self {
            items,
            destination: profile(route.destination)?,
            graph: build_graph(mappings.meanings.iter().map(Arc::as_ref)),
        })
    }

    pub(super) fn required(&self, route: Route) -> Result<Vec<String>, ApplicationError> {
        acquire::required(route, &self.graph, &self.items, &self.destination)
    }

    pub(super) fn plan(
        mut self,
        route: Route,
        refreshed: &BTreeSet<String>,
    ) -> Result<Plan, ApplicationError> {
        self.items.retain(|(id, item)| {
            *id != route.destination
                || item.state.as_ref().is_none_or(|state| state.tracked)
                || refreshed.contains(&item.key)
        });
        Ok(plan(
            route,
            &self.items,
            &self.graph,
            Some(&self.destination),
        )?)
    }
}

// Fields that the source doesn't list say nothing about the item.
fn interpret(source: Uuid, items: &mut [(Uuid, Item)], profile: &Profile) {
    for (_, item) in items.iter_mut().filter(|(id, _)| *id == source) {
        let capabilities = profile.capabilities_for(item);
        if let Some(state) = &mut item.state {
            state.fields.retain(|value| {
                capabilities
                    .and_then(|caps| caps.field(&value.field))
                    .is_some()
            });
        }
    }
}
