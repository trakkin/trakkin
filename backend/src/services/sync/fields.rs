use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::Domain;
use uuid::Uuid;

use super::{
    Contributor,
    coverage::{Graph, UnitKey, item_units},
};
use crate::models::catalog::{FieldValue, Item};

#[derive(Default)]
pub(super) struct Observations<'a>(BTreeMap<UnitKey, Vec<(Uuid, &'a Item)>>);

pub(super) struct Decision {
    pub value: FieldValue,
    pub contributors: BTreeSet<Contributor>,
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
