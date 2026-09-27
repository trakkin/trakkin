use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use uuid::Uuid;

use super::{
    FindingKind, Findings, Plan, SyncRequest, SyncService,
    acquire::{self, Acquisition},
    coverage::Graph,
    planner::{build_graph, plan_with_graph},
    policy::validate_request,
};
use crate::{
    error::ApplicationError,
    models::catalog::{Item, Profile},
    storage::{catalog::Snapshot, mappings::ContentMappings},
};

pub(super) struct Inputs {
    pub snapshot: Snapshot,
    pub(super) graph: Graph,
    findings: Findings,
}

fn interpret(
    request: &SyncRequest,
    items: &mut [(Uuid, Item)],
    profiles: &BTreeMap<Uuid, Profile>,
) -> Result<(), ApplicationError> {
    if request.sources.iter().any(|id| !profiles.contains_key(id)) {
        return Err(crate::storage::catalog::Error::Unavailable.into());
    }
    for (source, item) in items {
        let Some(profile) = profiles.get(source) else {
            continue;
        };
        let capabilities = profile.capabilities_for(item);
        if request.sources.contains(source)
            && let Some(state) = &mut item.state
        {
            state.fields.retain(|value| {
                capabilities
                    .and_then(|caps| caps.field(&value.field))
                    .is_some()
            });
        }
    }
    Ok(())
}

fn libraries(request: &SyncRequest) -> Vec<Uuid> {
    request
        .sources
        .iter()
        .chain(&request.destinations)
        .copied()
        .collect()
}

impl SyncService {
    pub(super) async fn capture(&self, request: &SyncRequest) -> Result<Inputs, ApplicationError> {
        validate_request(request)?;
        let snapshot = self.catalog.store.capture(&libraries(request)).await?;
        let roots: BTreeSet<_> = snapshot
            .items
            .iter()
            .flat_map(|(_, item)| item.address_roots())
            .collect();
        let mappings = self
            .mappings
            .resolve_content(&Vec::from_iter(roots))
            .await?;
        Inputs::new(request, snapshot, mappings)
    }
}

impl Inputs {
    fn new(
        request: &SyncRequest,
        mut snapshot: Snapshot,
        mappings: ContentMappings,
    ) -> Result<Self, ApplicationError> {
        interpret(request, &mut snapshot.items, &snapshot.profiles)?;
        let mut findings = Findings::default();
        for message in mappings.diagnostics {
            findings.note(FindingKind::MappingDiagnostic, None, message);
        }
        let graph = build_graph(&snapshot.items, mappings.meanings.iter().map(Arc::as_ref));
        Ok(Self {
            snapshot,
            graph,
            findings,
        })
    }

    pub(super) fn required(
        &self,
        request: &SyncRequest,
    ) -> Result<BTreeMap<Uuid, Vec<String>>, ApplicationError> {
        acquire::required(
            request,
            &self.graph,
            &self.snapshot.items,
            &self.snapshot.profiles,
        )
    }

    pub(super) fn plan(
        mut self,
        request: &SyncRequest,
        acquisition: Acquisition,
    ) -> Result<Plan, ApplicationError> {
        self.findings.merge(acquisition.findings);
        self.snapshot
            .profiles
            .retain(|id, _| !acquisition.unavailable.contains(id));
        self.snapshot.items.retain(|(id, item)| {
            !request.destinations.contains(id)
                || item.state.as_ref().is_none_or(|state| state.tracked)
                || acquisition.refreshed.contains(&(*id, item.key.clone()))
        });
        let mut plan = plan_with_graph(
            request,
            &self.snapshot.items,
            &self.graph,
            Some(&self.snapshot.profiles),
        )?;
        plan.findings.merge(self.findings);
        Ok(plan)
    }
}
