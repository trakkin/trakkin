use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::Domain;
use uuid::Uuid;

use super::{
    Contributor, Resolver, Selection,
    coverage::{Graph, UnitKey, item_units},
};
use crate::models::catalog::{Field, FieldValue, Item};

#[derive(Default)]
pub(super) struct Observations<'a>(BTreeMap<UnitKey, Vec<(Uuid, &'a Item)>>);

pub(super) struct Decision {
    pub value: FieldValue,
    pub contributors: BTreeSet<Contributor>,
    pub fallback: bool,
}

pub(super) enum Resolution {
    Missing,
    Conflict,
    Known(Decision),
}

impl<'a> Observations<'a> {
    pub fn insert(&mut self, graph: &Graph, item: &'a Item, source: Uuid) {
        if item.state.as_ref().is_some_and(|state| state.tracked) {
            for reference in graph.equivalent_units(item_units(item)) {
                self.0.entry(reference).or_default().push((source, item));
            }
        }
    }

    pub fn references(&self) -> impl Iterator<Item = &str> {
        self.0.keys().filter_map(|(domain, _)| match domain {
            Domain::Id(reference) => Some(reference.as_str()),
            _ => None,
        })
    }

    pub fn matched(&self, item: &Item) -> Vec<(Uuid, &'a Item)> {
        let mut seen = BTreeSet::new();
        item_units(item)
            .into_iter()
            .flat_map(|interval| {
                self.0
                    .get(&(interval.domain, interval.lower))
                    .into_iter()
                    .flatten()
                    .copied()
            })
            .filter(|(source, item)| seen.insert((*source, item.key.as_str())))
            .collect()
    }
}

pub(super) fn scalar_fields(selection: Selection) -> &'static [Field] {
    match selection {
        Selection::Progress => &[],
        Selection::Status => &[Field::Status],
    }
}

pub(super) fn resolve(
    matches: &[(Uuid, &Item)],
    sources: &[Uuid],
    field: &Field,
    resolver: Resolver,
) -> Resolution {
    let mut options = Vec::new();
    for &source in sources {
        let mut candidate: Option<Decision> = None;
        for (_, item) in matches.iter().filter(|(id, _)| *id == source) {
            let Some(observed) = item
                .state
                .as_ref()
                .and_then(|state| state.observation(field))
            else {
                continue;
            };
            let contributor = Contributor::observed(source, item, observed);
            match &mut candidate {
                None => {
                    candidate = Some(Decision {
                        value: observed.clone(),
                        contributors: BTreeSet::from([contributor]),
                        fallback: false,
                    })
                }
                Some(prior) if prior.value.value == observed.value => {
                    prior.value.changed_at = prior
                        .value
                        .changed_at
                        .zip(observed.changed_at)
                        .map(|(a, b)| a.max(b));
                    prior.contributors.insert(contributor);
                }
                _ => return Resolution::Conflict,
            }
        }
        options.extend(candidate);
    }
    if options.is_empty() {
        return Resolution::Missing;
    }
    let comparable = options.iter().all(|d| d.value.changed_at.is_some());
    let mut options = options.into_iter();
    let Some(mut chosen) = options.next() else {
        return Resolution::Missing;
    };
    for other in options {
        match resolver {
            Resolver::Unanimous if chosen.value.value != other.value.value => {
                return Resolution::Conflict;
            }
            Resolver::Unanimous => chosen.contributors.extend(other.contributors),
            Resolver::Latest
                if !comparable || other.value.changed_at == chosen.value.changed_at =>
            {
                chosen.fallback = true
            }
            Resolver::Latest if other.value.changed_at > chosen.value.changed_at => chosen = other,
            _ => {}
        }
    }
    chosen.value.changed_at = None;
    Resolution::Known(chosen)
}
