use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use uuid::Uuid;

use super::{
    ContentEvidence, FindingKind, Findings, Preview, PreviewRequest, Selection,
    acquire::{self, Acquisition},
    content::{self, Matching},
    coverage::Graph,
    history,
    planner::{build_graph, plan_with_graph},
    policy::validate_request,
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::catalog::{Field, Item, Profile},
    services::catalog::CatalogService,
    storage::{
        catalog::{Scope, Snapshot},
        mappings::{ContentMappings, MappingStore},
        sync::Lock,
    },
};

type Locks = BTreeMap<(Uuid, String), Vec<Lock>>;

#[derive(Clone)]
pub struct PreviewService {
    pub catalog: CatalogService,
    pub mappings: Arc<MappingStore>,
}

pub(super) struct Inputs {
    pub snapshot: Snapshot,
    pub(super) graph: Graph,
    findings: Findings,
    pub(super) mapping_revision: String,
}

fn interpret(
    request: &PreviewRequest,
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
        let observed_scale = item.rating_scale.take();
        let capabilities = profile.apply_to(item);
        if request.sources.contains(source)
            && let Some(state) = &mut item.state
        {
            state.fields.retain(|value| {
                capabilities
                    .and_then(|caps| caps.field(&value.field))
                    .is_some()
            });
            if observed_scale != item.rating_scale
                && state.fields.iter().any(|v| v.field == Field::Rating)
                && selected(request, Selection::Rating)
            {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::InvalidProviderData,
                    format!(
                        "Rating scale changed for source {source}; rescan before transferring scores"
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn selected(request: &PreviewRequest, data: Selection) -> bool {
    request.selections.iter().any(|s| s.data == data)
}

fn libraries(request: &PreviewRequest) -> Vec<Uuid> {
    request
        .sources
        .iter()
        .chain(&request.destinations)
        .copied()
        .collect()
}

impl PreviewService {
    pub async fn preview(
        &self,
        user_id: Uuid,
        request: &PreviewRequest,
    ) -> Result<Preview, ApplicationError> {
        self.with_locks(user_id, request, &BTreeMap::new()).await
    }

    pub(super) async fn with_locks(
        &self,
        user_id: Uuid,
        request: &PreviewRequest,
        locks: &Locks,
    ) -> Result<Preview, ApplicationError> {
        self.capture(user_id, request)
            .await?
            .plan(request, locks, None)
    }

    pub(super) async fn capture(
        &self,
        user_id: Uuid,
        request: &PreviewRequest,
    ) -> Result<Inputs, ApplicationError> {
        validate_request(request)?;
        self.capture_scope(
            user_id,
            request,
            &libraries(request),
            selected(request, Selection::History),
            Scope::All,
        )
        .await
    }

    pub(super) async fn capture_scope(
        &self,
        user_id: Uuid,
        request: &PreviewRequest,
        libraries: &[Uuid],
        history: bool,
        mut scope: Scope<'_>,
    ) -> Result<Inputs, ApplicationError> {
        loop {
            let snapshot = self
                .catalog
                .store
                .capture(user_id, libraries, &request.sources, history, scope)
                .await?;
            let mappings = self
                .mappings
                .resolve_content(&content::roots(&snapshot.items))
                .await?;
            if snapshot
                .scope_revision
                .as_ref()
                .is_some_and(|revision| *revision != mappings.revision)
            {
                scope = Scope::All;
                continue;
            }
            return Inputs::new(request, snapshot, mappings);
        }
    }
}

impl Inputs {
    fn new(
        request: &PreviewRequest,
        mut snapshot: Snapshot,
        mappings: ContentMappings,
    ) -> Result<Self, ApplicationError> {
        let mapping_revision = mappings.revision.clone();
        interpret(request, &mut snapshot.items, &snapshot.profiles)?;
        let matching = Matching::new(request, &snapshot.profiles, &snapshot.precedences);
        let (relations, findings) = content::apply(mappings, &mut snapshot.items, &matching)?;
        let graph = build_graph(&snapshot.items, relations.iter().map(Arc::as_ref));
        Ok(Self {
            snapshot,
            graph,
            findings,
            mapping_revision,
        })
    }

    pub(super) fn required(
        &self,
        request: &PreviewRequest,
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
        request: &PreviewRequest,
        locks: &Locks,
        acquisition: Option<Acquisition>,
    ) -> Result<Preview, ApplicationError> {
        if let Some(acquisition) = acquisition {
            self.findings.merge(acquisition.findings);
            self.snapshot
                .profiles
                .retain(|id, _| !acquisition.unavailable.contains(id));
            self.snapshot.items.retain(|(id, item)| {
                !request.destinations.contains(id)
                    || item.state.as_ref().is_none_or(|state| state.tracked)
                    || acquisition.refreshed.contains(&(*id, item.key.clone()))
            });
        } else {
            for (id, refs) in self.required(request)? {
                let cached = self
                    .snapshot
                    .items
                    .iter()
                    .filter(|(source, _)| *source == id)
                    .flat_map(|(_, item)| item.references())
                    .collect::<BTreeSet<_>>();
                for reference in refs.into_iter().filter(|r| !cached.contains(r.as_str())) {
                    self.findings.note(
                        FindingKind::LookupFailed,
                        Some(id),
                        format!("Trakkin needs to look up {reference} in the destination library before it can add the entry."),
                    );
                }
            }
        }
        let Snapshot {
            items,
            profiles,
            basis,
            events,
            ..
        } = self.snapshot;
        let mut findings = self.findings;
        for library in basis.iter().filter(|row| row.incomplete) {
            findings.note(
                FindingKind::Safeguard,
                Some(library.id),
                "The last scan was incomplete. Check the saved values before approving changes.",
            );
        }
        let mut eligible = request.clone();
        for route in &mut eligible.memberships {
            if basis.iter().any(|row| {
                row.incomplete && (row.id == route.source || row.id == route.destination)
            }) {
                route.mirror = false;
            }
        }
        let mut preview = plan_with_graph(&eligible, &items, &self.graph, Some(&profiles), locks)?;
        if selected(request, Selection::History) {
            let pending = history::plan(request, &self.graph, &items, &profiles, events);
            for write in pending.writes {
                if locks
                    .get(&(write.destination, write.item_key.clone()))
                    .is_some_and(|current| write.effects.blocked_by_lock(current, &[], false))
                {
                    findings.write(
                        FindingKind::Locked,
                        &write,
                        "History affects a locked field".into(),
                    );
                } else {
                    preview.writes.push(write);
                }
            }
            findings.merge(pending.findings);
        }
        let mut evidence = ContentEvidence::for_preview(basis, request, self.mapping_revision);
        evidence.coverage = Some(crate::models::sync::PlanCoverage { items: items.len() });
        self.graph.checked()?;
        preview.findings.merge(findings);
        preview.evidence = Some(evidence);
        Ok(preview)
    }
}
