use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::Meaning;
use uuid::Uuid;

use super::{
    Contributor, Plan, ProposedWrite, Unmatched,
    coverage::{Coverage, Graph, Incomplete},
};
use crate::models::{
    catalog::{Field, FieldValue, Item, ItemValue as Value, Profile, State},
    sync::{Operation, Route},
};

#[derive(Default)]
struct Facts {
    progress: Coverage,
    completed: Coverage,
}

struct Decision {
    value: FieldValue,
    contributors: BTreeSet<Contributor>,
}

struct Authority<'a> {
    destination: Uuid,
    item: &'a Item,
    profile: Option<&'a Profile>,
    create: bool,
}

pub(super) fn build_graph<'a>(meanings: impl IntoIterator<Item = &'a Meaning>) -> Graph {
    let mut graph = Graph::default();
    for relation in meanings {
        graph.mapping(relation);
    }
    graph
}

impl Facts {
    fn capture(source: Uuid, items: &[(Uuid, Item)], graph: &Graph) -> Result<Self, Incomplete> {
        let mut facts = Self::default();
        for (id, item) in items {
            if *id == source {
                facts.progress.observe(item, source)?;
                facts.completed.observe_completion(item, source)?;
            }
        }
        graph.propagate(&mut facts.progress)?;
        graph.propagate(&mut facts.completed)?;
        Ok(facts)
    }

    fn decide<'a>(&'a self, item: &'a Item, matched: &mut BTreeSet<&'a str>) -> Vec<Decision> {
        let contributors = self.progress.contributors(item);
        matched.extend(contributors.map(|contributor| contributor.item_key.as_str()));
        let mut decisions = Vec::new();
        for counter in item.counters() {
            let axis = counter.field.as_str();
            let field = Field::Progress { axis: axis.into() };
            if let Some(m) = self.progress.progress(item, counter) {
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
    route: Route,
    items: &[(Uuid, Item)],
    graph: &Graph,
    profile: Option<&Profile>,
) -> Result<Plan, Incomplete> {
    let facts = Facts::capture(route.source, items, graph)?;
    let mut matched = BTreeSet::new();
    let mut writes = Vec::new();
    for (destination, item) in items.iter().filter(|(id, _)| *id == route.destination) {
        if profile.is_some() && item.state.is_none() {
            continue;
        }
        let decisions = facts.decide(item, &mut matched);
        let authority = Authority {
            destination: *destination,
            item,
            profile,
            create: item.state.as_ref().is_some_and(|state| !state.tracked),
        };
        writes.extend(authority.authorize(decisions));
    }
    let items: Vec<_> = items
        .iter()
        .filter(|(id, _)| *id == route.source)
        .map(|(_, item)| item)
        .collect();
    Ok(Plan {
        writes,
        unmatched: unmatched(&items, &matched),
    })
}

// Progress never goes back.
fn advances(state: Option<&State>, next: &FieldValue) -> bool {
    match (
        state.and_then(|state| state.value(&next.field)),
        &next.value,
    ) {
        (Some(Value::Count(old)), Value::Count(new)) => old < new,
        (Some(old), new) => old != new,
        (None, _) => true,
    }
}

// Episodes without a match are counted under the show that contains them.
fn unmatched(items: &[&Item], matched: &BTreeSet<&str>) -> Vec<Unmatched> {
    let keys = items.iter().map(|item| item.key.as_str());
    let by_key: BTreeMap<_, _> = keys.zip(0..).collect();
    let mut counts: BTreeMap<usize, i64> = BTreeMap::new();
    for (mut index, item) in items.iter().enumerate() {
        if !watched(item) || matched.contains(item.key.as_str()) {
            continue;
        }
        let mut seen = BTreeSet::from([index]);
        while let Some(parent) = &items[index].parent
            && let Some(&parent) = by_key.get(parent.as_str())
            && seen.insert(parent)
        {
            index = parent;
        }
        *counts.entry(index).or_default() += 1;
    }
    counts
        .into_iter()
        .map(|(index, count)| Unmatched {
            key: items[index].key.clone(),
            title: items[index].title.clone(),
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
