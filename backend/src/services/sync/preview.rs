use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use uuid::Uuid;

use super::{
    ContentEvidence, FindingKind, Findings, Preview, PreviewRequest, Selection,
    acquire::{self, Acquisition},
    content::{self, Matching},
    coverage::{Graph, item_units},
    history,
    planner::{build_graph, plan_with_graph},
    policy::validate_request,
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::catalog::{Field, Item, ItemValue, Profile},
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
        return Err(crate::storage::catalog::CatalogError::Unavailable.into());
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
        self.capture(user_id, request, None, None)
            .await?
            .plan(request, locks, None)
    }

    pub(super) async fn capture(
        &self,
        user_id: Uuid,
        request: &PreviewRequest,
        previous: Option<&ContentEvidence>,
        acquisition: Option<&Acquisition>,
    ) -> Result<Inputs, ApplicationError> {
        validate_request(request)?;
        self.capture_scope(
            user_id,
            request,
            &libraries(request),
            acquisition,
            previous.map_or(Scope::All, Scope::Since),
        )
        .await
    }

    pub(super) async fn capture_scope(
        &self,
        user_id: Uuid,
        request: &PreviewRequest,
        libraries: &[Uuid],
        acquisition: Option<&Acquisition>,
        mut scope: Scope<'_>,
    ) -> Result<Inputs, ApplicationError> {
        let history = selected(request, Selection::History) && !matches!(scope, Scope::Related(_));
        loop {
            let mut snapshot = self
                .catalog
                .store
                .capture(user_id, libraries, &request.sources, history, scope)
                .await?;
            if let Some(acquired) = acquisition {
                snapshot.items.retain(|(id, item)| {
                    !request.destinations.contains(id) || acquired.includes(*id, item)
                });
            }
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
            return Inputs::new(request, snapshot, mappings, acquisition);
        }
    }
}

pub(crate) async fn replay(
    tx: &mut PgConnection,
    user_id: Uuid,
    request: &PreviewRequest,
    references: &[String],
) -> Result<Preview, ApplicationError> {
    let snapshot = Snapshot::read(
        tx,
        user_id,
        &libraries(request),
        &request.sources,
        selected(request, Selection::History),
        Scope::Related(references),
    )
    .await?;
    let mappings = MappingStore::resolve_in(tx, &content::roots(&snapshot.items)).await?;
    Inputs::new(request, snapshot, mappings, None)?.plan(request, &Locks::new(), None)
}

fn capture_candidates(
    evidence: &mut ContentEvidence,
    items: &[(Uuid, Item)],
    graph: &Graph,
    preview: &Preview,
) {
    if preview.writes.is_empty() {
        return;
    }
    let wanted = preview
        .writes
        .iter()
        .map(|write| (write.destination, write.item_key.as_str()))
        .collect::<BTreeSet<_>>();
    let targets = items
        .iter()
        .filter(|(source, item)| wanted.contains(&(*source, item.key.as_str())))
        .map(|(source, item)| (*source, &item.key, graph.equivalent_units(item_units(item))))
        .collect::<Vec<_>>();
    let mut index = targets
        .iter()
        .flat_map(|(_, _, units)| units)
        .map(|unit| (unit, Vec::new()))
        .collect::<BTreeMap<_, _>>();
    for (source, item) in items {
        let mut interpretation = None;
        for unit in item_units(item) {
            if let Some(candidates) = index.get_mut(&(unit.domain, unit.lower)) {
                let digest = interpretation.get_or_insert_with(|| item.interpretation());
                candidates.push((source, item.key.as_str(), digest.clone()));
            }
        }
    }
    for (destination, item_key, units) in &targets {
        let mut hash = Sha256::new();
        for key in units {
            let candidates = index.get(key).filter(|matches| !matches.is_empty());
            hash.update(
                serde_json::to_vec(&(key.0.json(), key.1.to_string(), candidates))
                    .expect("candidate evidence serializes"),
            );
        }
        evidence
            .candidates
            .entry(*destination)
            .or_default()
            .insert((*item_key).clone(), hash.finalize().into());
    }
}

impl Inputs {
    fn new(
        request: &PreviewRequest,
        mut snapshot: Snapshot,
        mappings: ContentMappings,
        acquisition: Option<&Acquisition>,
    ) -> Result<Self, ApplicationError> {
        let mapping_revision = mappings.revision.clone();
        interpret(request, &mut snapshot.items, &snapshot.profiles)?;
        let mut matching = Matching::new(request, &snapshot.profiles, &snapshot.precedences);
        if request.rules.create_entries {
            matching.lookups = acquisition.map(|a| &a.lookups);
        }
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
            if selected(request, Selection::History) {
                &self.snapshot.events
            } else {
                &[]
            },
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
        } else {
            for (id, refs) in self.required(request)? {
                let cached = self
                    .snapshot
                    .items
                    .iter()
                    .filter(|(source, _)| *source == id)
                    .flat_map(|(_, item)| acquire::lookup_roots(item))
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
            scope_revision,
            items,
            profiles,
            basis,
            events,
            precedences: _,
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
            let pending = history::plan(request, &self.graph, &items, &profiles, &events);
            // Marking a title watched first would give it today's date and lose the original time.
            let first_watches = pending
                .writes
                .iter()
                .filter(|write| {
                    profiles[&write.destination].first_watch_only
                        || write
                            .contributors
                            .iter()
                            .any(|c| profiles[&c.source].first_watch_only)
                })
                .map(|write| (write.destination, write.item_key.as_str()))
                .collect::<BTreeSet<_>>();
            preview.writes.retain(|write| {
                if !first_watches.contains(&(write.destination, write.item_key.as_str())) {
                    return true;
                }
                if write.fields.iter().any(|value| {
                    value.field != Field::Completed || value.value != Some(ItemValue::Flag(true))
                }) {
                    findings.write(
                        FindingKind::Conflict,
                        write,
                        "Sync the first play before applying other changes to this item.".into(),
                    );
                }
                false
            });
            preview.writes.extend(pending.writes);
            findings.merge(pending.findings);
        }
        if selected(request, Selection::Progress)
            && request
                .destinations
                .iter()
                .any(|id| profiles.get(id).is_some_and(|p| p.first_watch_only))
        {
            history::date_completions(&mut preview, &items, &profiles, &events);
        }
        if !locks.is_empty() {
            preview.writes.retain(|write| {
                if !write.events.is_empty()
                    && locks
                        .get(&(write.destination, write.item_key.clone()))
                        .is_some_and(|current| write.blocked(current))
                {
                    findings.write(
                        FindingKind::Locked,
                        write,
                        "History affects a locked field".into(),
                    );
                    return false;
                }
                true
            });
        }
        let mut evidence = ContentEvidence::for_preview(basis, request, self.mapping_revision);
        evidence.coverage = Some(crate::models::sync::PlanCoverage {
            items: items.len(),
            incremental: scope_revision.is_some(),
        });
        capture_candidates(&mut evidence, &items, &self.graph, &preview);
        self.graph.checked()?;
        preview.findings.merge(findings);
        preview.evidence = Some(evidence);
        Ok(preview)
    }
}
