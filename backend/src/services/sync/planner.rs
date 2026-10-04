use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::Meaning;
use uuid::Uuid;

use super::{
    Contributor, FindingKind, Findings, Preview, PreviewRequest, ProposedWrite, Resolver,
    coverage::{Coverage, Graph, Incomplete},
    fields::{self, Decision},
    policy::allowed,
};
use crate::models::{
    catalog::{Field, FieldValue, Item, ItemValue as Value, Profile},
    sync::Operation,
};

#[derive(Default)]
struct Progress {
    covered: Coverage,
    uncovered: Coverage,
    issues: super::coverage::Issues,
}

struct Facts<'a> {
    observations: fields::Observations<'a>,
    progress: Progress,
    completed: Coverage,
    incomplete: Coverage,
}

struct Authority<'a> {
    request: &'a PreviewRequest,
    destination: Uuid,
    item: &'a Item,
    anchored: &'a BTreeMap<(Uuid, &'a str), &'a Item>,
    profile: Option<&'a Profile>,
    create: bool,
}

pub(super) fn build_graph<'a>(
    items: &[(Uuid, Item)],
    meanings: impl IntoIterator<Item = &'a Meaning>,
) -> Graph {
    tracing::trace!(items = items.len(), "building decision graph");
    let mut graph = Graph::default();
    for relation in meanings {
        graph.mapping(relation);
    }
    graph
}

fn settle(
    graph: &Graph,
    request: &PreviewRequest,
    progress: Option<&super::Selected>,
    issues: &mut super::coverage::Issues,
    mut covered: Coverage,
    mut uncovered: Coverage,
) -> Result<(Coverage, Coverage), Incomplete> {
    let Some(progress) = progress else {
        return Ok((covered, uncovered));
    };
    graph.propagate(&mut covered, false, progress.resolver == Resolver::Union)?;
    graph.propagate(&mut uncovered, true, false)?;
    if progress.resolver == Resolver::Union {
        return covered.resolve(&uncovered, &request.sources, progress.resolver, issues);
    }
    let (mut resolved, _) =
        covered.resolve(&uncovered, &request.sources, progress.resolver, issues)?;
    graph.propagate(&mut resolved, false, true)?;
    resolved.resolve(&uncovered, &request.sources, progress.resolver, issues)
}

impl Progress {
    fn observe(&mut self, item: &Item, source: Uuid) -> Result<(), Incomplete> {
        self.covered.observe(item, source, false)?;
        self.uncovered.observe(item, source, true)
    }

    fn resolve(
        &mut self,
        graph: &Graph,
        request: &PreviewRequest,
        selected: Option<&super::Selected>,
    ) -> Result<(), Incomplete> {
        (self.covered, self.uncovered) = settle(
            graph,
            request,
            selected,
            &mut self.issues,
            std::mem::take(&mut self.covered),
            std::mem::take(&mut self.uncovered),
        )?;
        self.issues.propagate(graph)
    }

    fn contributors<'a>(&'a self, item: &'a Item) -> impl Iterator<Item = &'a Contributor> {
        self.covered
            .contributors(item)
            .chain(self.uncovered.contributors(item))
    }
}

impl<'a> Facts<'a> {
    fn capture(
        request: &PreviewRequest,
        items: &'a [(Uuid, Item)],
        graph: &Graph,
    ) -> Result<Self, Incomplete> {
        let mut observations = fields::Observations::default();
        let mut progress = Progress::default();
        let mut completed = Coverage::default();
        let mut incomplete = Coverage::default();
        let selected = request.selections.first();
        for (source, item) in items {
            if request.sources.contains(source) {
                observations.insert(graph, item, *source);
                if selected.is_some() {
                    progress.observe(item, *source)?;
                    completed.observe_completion(item, *source, false)?;
                    incomplete.observe_completion(item, *source, true)?;
                }
            }
        }
        let (completed, incomplete) = settle(
            graph,
            request,
            selected,
            &mut progress.issues,
            completed,
            incomplete,
        )?;
        progress.resolve(graph, request, selected)?;
        graph.checked()?;
        Ok(Self {
            observations,
            progress,
            completed,
            incomplete,
        })
    }

    fn decide(
        &self,
        request: &PreviewRequest,
        destination: Uuid,
        item: &Item,
        findings: &mut Findings,
        matched: &mut BTreeSet<(Uuid, String)>,
    ) -> Vec<Decision> {
        let matches = self.observations.matched(item);
        matched.extend(matches.iter().map(|(id, item)| (*id, item.key.clone())));
        matched.extend(
            self.progress
                .contributors(item)
                .map(|c| (c.source, c.item_key.clone())),
        );
        let (conflict, fallback) = self.progress.issues.check(item);
        if conflict {
            findings.item(
                FindingKind::Conflict,
                destination,
                item,
                Some(
                    "A source reports conflicting completion for the same mapped positions".into(),
                ),
            );
            return vec![];
        }
        let mut decisions = Vec::new();
        if fallback {
            findings.item(
                FindingKind::PrecedenceFallback,
                destination,
                item,
                Some(
                    "Trakkin used source order because it couldn't compare completion times."
                        .into(),
                ),
            );
        }
        for counter in item.counters() {
            let axis = counter.field.as_str();
            let measured = self
                .progress
                .covered
                .progress(item, counter, request.progress_counting);
            if let Some(progress) = &measured
                && progress.prefix < progress.highest
            {
                findings.item(FindingKind::ProgressGap, destination, item, Some(format!(
                    "{axis}: gap at {}; contiguous progress stops at {}; the highest known position is {}.",
                    progress.prefix + 1, progress.prefix, progress.highest,
                )));
            }
            let field = Field::Progress { axis: axis.into() };
            if let Some(m) = measured.filter(|m| m.count > 0) {
                decisions.push(decision(field, Value::Count(m.count), m.contributors));
            }
        }
        if item
            .state
            .as_ref()
            .is_some_and(|state| state.value(&Field::Completed).is_some())
        {
            let completion = self
                .completed
                .complete(item)
                .map(|sources| (true, sources))
                .or_else(|| self.incomplete.denied(item).map(|sources| (false, sources)));
            if completion.is_none() && self.progress.covered.contributors(item).next().is_some() {
                findings.item(
                    FindingKind::UnsupportedDirection,
                    destination,
                    item,
                    Some("A total count doesn't say which items you completed.".into()),
                );
            }
            decisions.extend(
                completion
                    .map(|(flag, sources)| decision(Field::Completed, Value::Flag(flag), sources)),
            );
        }
        decisions
    }
}

fn decision(field: Field, value: Value, contributors: BTreeSet<Contributor>) -> Decision {
    Decision {
        value: FieldValue {
            field,
            value,
            changed_at: None,
        },
        contributors,
    }
}

impl Authority<'_> {
    fn assess(&self, decision: Decision, findings: &mut Findings) -> Option<Decision> {
        let value = &decision.value;
        let state = self.item.state.as_ref();
        if state.and_then(|state| state.value(&value.field)) == Some(&value.value) {
            return None;
        }
        let reason = if self.create && !self.request.rules.create_entries {
            FindingKind::EntryCreationDisabled
        } else if !allowed(&self.request.rules, state, value) {
            FindingKind::Safeguard
        } else if self.profile.is_some_and(|profile| {
            profile.maximum_writes == 0
                || !profile
                    .capabilities_for(self.item)
                    .is_some_and(|capabilities| {
                        (!self.create || capabilities.creatable) && capabilities.can_write(value)
                    })
        }) {
            FindingKind::UnsupportedField
        } else {
            return Some(decision);
        };
        findings.item(
            reason,
            self.destination,
            self.item,
            Some(field_name(&value.field)),
        );
        None
    }

    fn authorize(
        &self,
        decisions: Vec<Decision>,
        findings: &mut Findings,
    ) -> Option<ProposedWrite> {
        let accepted = decisions
            .into_iter()
            .filter_map(|decision| self.assess(decision, findings))
            .collect::<Vec<_>>();
        if accepted.is_empty() {
            return None;
        }
        let mut contributors = BTreeSet::new();
        let fields: Vec<_> = accepted
            .into_iter()
            .map(|decision| {
                contributors.extend(decision.contributors.into_iter().map(|mut contributor| {
                    contributor.destination_field = Some(decision.value.field.clone());
                    contributor.matched_via = self
                        .anchored
                        .get(&(contributor.source, contributor.item_key.as_str()))
                        .and_then(|item| item.matched_via(&self.destination));
                    contributor
                }));
                decision.value
            })
            .collect();
        Some(ProposedWrite {
            mutation: self.profile.and_then(|p| p.mutation.clone()),
            interpretation: self.item.interpretation(),
            references: self.item.identity_roots(),
            destination: self.destination,
            item_key: self.item.key.clone(),
            title: self.item.title.clone(),
            progress_counters: self.item.scaled_counters(&fields),
            before: self.item.observed(&fields),
            fields,
            contributors,
            operation: if self.create {
                Operation::Create
            } else {
                Operation::Update
            },
        })
    }
}

pub fn plan<'a>(
    request: &PreviewRequest,
    items: &[(Uuid, Item)],
    meanings: impl IntoIterator<Item = &'a Meaning>,
) -> Preview {
    plan_with_graph(request, items, &build_graph(items, meanings), None).unwrap_or_else(|_| {
        let mut findings = Findings::default();
        findings.note(
            FindingKind::PlanningFailed,
            None,
            "Incomplete mapping computation; no writes are authorized",
        );
        Preview {
            writes: Vec::new(),
            findings,
            evidence: None,
        }
    })
}

pub(super) fn plan_with_graph(
    request: &PreviewRequest,
    items: &[(Uuid, Item)],
    graph: &Graph,
    profiles: Option<&BTreeMap<Uuid, Profile>>,
) -> Result<Preview, Incomplete> {
    let facts = Facts::capture(request, items, graph)?;
    let anchored = items
        .iter()
        .filter(|(_, item)| !item.anchors.is_empty())
        .map(|(library, item)| ((*library, item.key.as_str()), item))
        .collect::<BTreeMap<_, _>>();
    let mut matched_sources = BTreeSet::new();
    let mut findings = Findings::default();
    let mut writes = Vec::new();
    for (destination, item) in items
        .iter()
        .filter(|(id, _)| request.destinations.contains(id))
    {
        let profile = profiles.and_then(|profiles| profiles.get(destination));
        if profiles.is_some() && (profile.is_none() || item.state.is_none()) {
            continue;
        }
        let decisions = facts.decide(
            request,
            *destination,
            item,
            &mut findings,
            &mut matched_sources,
        );
        let authority = Authority {
            request,
            destination: *destination,
            item,
            anchored: &anchored,
            profile,
            create: item.state.as_ref().is_some_and(|state| !state.tracked),
        };
        writes.extend(authority.authorize(decisions, &mut findings));
    }
    let unmatched = items.iter().filter(|(source, item)| {
        request.sources.contains(source)
            && item
                .state
                .as_ref()
                .is_some_and(|state| state.tracked && !state.fields.is_empty())
            && !matched_sources.contains(&(*source, item.key.clone()))
    });
    for (source, item) in unmatched {
        findings.item(FindingKind::NoDestinationMatch, *source, item, None);
    }
    graph.checked()?;
    Ok(Preview {
        writes,
        findings,
        evidence: None,
    })
}

pub(super) fn field_name(field: &Field) -> String {
    match field {
        Field::Progress { axis } => return format!("Progress ({axis})"),
        Field::Completed => "Completion",
    }
    .into()
}
