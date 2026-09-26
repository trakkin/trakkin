use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::Meaning;
use uuid::Uuid;

use super::{
    Contributor, Plan, ProposedWrite, Resolver, SyncRequest, Unmatched,
    coverage::{Conflicts, Coverage, Graph, Incomplete},
    fields::{self, Decision},
    policy::advances,
};
use crate::models::{
    catalog::{Field, FieldValue, Item, ItemValue as Value, Profile},
    sync::Operation,
};

#[derive(Default)]
struct Progress {
    covered: Coverage,
    uncovered: Coverage,
    conflicts: Conflicts,
}

struct Facts<'a> {
    observations: fields::Observations<'a>,
    progress: Progress,
    completed: Coverage,
}

struct Authority<'a> {
    destination: Uuid,
    item: &'a Item,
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
    request: &SyncRequest,
    progress: Option<&super::Selected>,
    conflicts: &mut Conflicts,
    mut covered: Coverage,
    mut uncovered: Coverage,
) -> Result<(Coverage, Coverage), Incomplete> {
    let Some(progress) = progress else {
        return Ok((covered, uncovered));
    };
    graph.propagate(&mut covered, false, progress.resolver == Resolver::Union)?;
    graph.propagate(&mut uncovered, true, false)?;
    if progress.resolver == Resolver::Union {
        return covered.resolve(&uncovered, &request.sources, progress.resolver, conflicts);
    }
    let (mut resolved, _) =
        covered.resolve(&uncovered, &request.sources, progress.resolver, conflicts)?;
    graph.propagate(&mut resolved, false, true)?;
    resolved.resolve(&uncovered, &request.sources, progress.resolver, conflicts)
}

impl Progress {
    fn observe(&mut self, item: &Item, source: Uuid) -> Result<(), Incomplete> {
        self.covered.observe(item, source, false)?;
        self.uncovered.observe(item, source, true)
    }

    fn resolve(
        &mut self,
        graph: &Graph,
        request: &SyncRequest,
        selected: Option<&super::Selected>,
    ) -> Result<(), Incomplete> {
        (self.covered, self.uncovered) = settle(
            graph,
            request,
            selected,
            &mut self.conflicts,
            std::mem::take(&mut self.covered),
            std::mem::take(&mut self.uncovered),
        )?;
        self.conflicts.propagate(graph)
    }

    fn contributors<'a>(&'a self, item: &'a Item) -> impl Iterator<Item = &'a Contributor> {
        self.covered
            .contributors(item)
            .chain(self.uncovered.contributors(item))
    }
}

impl<'a> Facts<'a> {
    fn capture(
        request: &SyncRequest,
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
        let (completed, _) = settle(
            graph,
            request,
            selected,
            &mut progress.conflicts,
            completed,
            incomplete,
        )?;
        progress.resolve(graph, request, selected)?;
        graph.checked()?;
        Ok(Self {
            observations,
            progress,
            completed,
        })
    }

    fn decide(
        &self,
        request: &SyncRequest,
        item: &Item,
        matched: &mut BTreeSet<(Uuid, String)>,
    ) -> Vec<Decision> {
        let matches = self.observations.matched(item);
        matched.extend(matches.iter().map(|(id, item)| (*id, item.key.clone())));
        matched.extend(
            self.progress
                .contributors(item)
                .map(|c| (c.source, c.item_key.clone())),
        );
        if self.progress.conflicts.check(item) {
            return vec![];
        }
        let mut decisions = Vec::new();
        for counter in item.counters() {
            let axis = counter.field.as_str();
            let measured = self
                .progress
                .covered
                .progress(item, counter, request.progress_counting);
            let field = Field::Progress { axis: axis.into() };
            if let Some(m) = measured {
                decisions.push(decision(field, Value::Count(m.count), m.contributors));
            }
        }
        if item
            .state
            .as_ref()
            .is_some_and(|state| state.value(&Field::Completed).is_some())
        {
            decisions.extend(
                self.completed
                    .complete(item)
                    .map(|sources| decision(Field::Completed, Value::Flag(true), sources)),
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
    fn accepts(&self, value: &FieldValue) -> bool {
        advances(self.item.state.as_ref(), value)
            && self.profile.is_none_or(|profile| {
                profile.maximum_writes > 0
                    && profile
                        .capabilities_for(self.item)
                        .is_some_and(|capabilities| {
                            (!self.create || capabilities.creatable)
                                && capabilities.can_write(value)
                        })
            })
    }

    fn authorize(&self, decisions: Vec<Decision>) -> Option<ProposedWrite> {
        let accepted = decisions
            .into_iter()
            .filter(|decision| self.accepts(&decision.value))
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
                    contributor
                }));
                decision.value
            })
            .collect();
        Some(ProposedWrite {
            interpretation: self.item.interpretation(),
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

pub(super) fn plan(
    request: &SyncRequest,
    items: &[(Uuid, Item)],
    graph: &Graph,
    profiles: Option<&BTreeMap<Uuid, Profile>>,
) -> Result<Plan, Incomplete> {
    let facts = Facts::capture(request, items, graph)?;
    let mut matched = BTreeSet::new();
    let mut writes = Vec::new();
    for (destination, item) in items
        .iter()
        .filter(|(id, _)| request.destinations.contains(id))
    {
        let profile = profiles.and_then(|profiles| profiles.get(destination));
        if profiles.is_some() && (profile.is_none() || item.state.is_none()) {
            continue;
        }
        let decisions = facts.decide(request, item, &mut matched);
        let authority = Authority {
            destination: *destination,
            item,
            profile,
            create: item.state.as_ref().is_some_and(|state| !state.tracked),
        };
        writes.extend(authority.authorize(decisions));
    }
    graph.checked()?;
    Ok(Plan {
        writes,
        unmatched: unmatched(request, items, &matched),
    })
}

// Episodes without a match are counted under the show that contains them.
fn unmatched(
    request: &SyncRequest,
    items: &[(Uuid, Item)],
    matched: &BTreeSet<(Uuid, String)>,
) -> Vec<Unmatched> {
    let by_key: BTreeMap<_, _> = items
        .iter()
        .enumerate()
        .map(|(index, (source, item))| ((*source, item.key.as_str()), index))
        .collect();
    let mut counts: BTreeMap<usize, i64> = BTreeMap::new();
    for (mut index, (source, item)) in items.iter().enumerate() {
        if !request.sources.contains(source)
            || !watched(item)
            || matched.contains(&(*source, item.key.clone()))
        {
            continue;
        }
        let mut seen = BTreeSet::from([index]);
        while let Some(parent) = &items[index].1.parent
            && let Some(&parent) = by_key.get(&(*source, parent.as_str()))
            && seen.insert(parent)
        {
            index = parent;
        }
        *counts.entry(index).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(index, count)| Unmatched {
            key: items[index].1.key.clone(),
            title: items[index].1.title.clone(),
            count,
        })
        .collect()
}

fn watched(item: &Item) -> bool {
    item.state
        .iter()
        .filter(|state| state.tracked)
        .flat_map(|state| &state.fields)
        .any(|value| !matches!(value.value, Value::Flag(false) | Value::Count(0)))
}
