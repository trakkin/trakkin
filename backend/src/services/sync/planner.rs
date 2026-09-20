use std::collections::{BTreeMap, BTreeSet};

use crate::{
    mappings::{Mappings, Position},
    models::{
        catalog::{ContentAddress, Field, FieldValue, Item, ItemValue, ProgressCounter},
        sync::{Change, Contributor, Plan, Unmatched},
    },
};

// What the source has completed, by every address that is known for it.
pub struct Watched<'a> {
    items: &'a [Item],
    addresses: BTreeMap<Position, BTreeSet<usize>>,
}

impl<'a> Watched<'a> {
    pub fn new(items: &'a [Item], mappings: &Mappings) -> Self {
        let mut addresses: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        for (index, item) in items.iter().enumerate() {
            for address in completed_positions(item) {
                for counterpart in mappings.counterparts(&address) {
                    addresses.entry(counterpart).or_default().insert(index);
                }
                addresses.entry(address).or_default().insert(index);
            }
        }
        Self { items, addresses }
    }

    pub fn missing_references(&self, destinations: &[Item]) -> Vec<String> {
        let known: BTreeSet<_> = destinations
            .iter()
            .flat_map(|item| &item.addresses)
            .filter_map(ContentAddress::root)
            .collect();
        let references: BTreeSet<_> = self
            .addresses
            .keys()
            .map(|address| address.domain.root().as_str())
            .filter(|reference| !known.contains(*reference))
            .collect();
        references.into_iter().map(str::to_owned).collect()
    }

    pub fn plan(&self, destinations: &[Item]) -> Plan {
        let keys = destinations.iter().map(|item| item.key.as_str());
        let by_key: BTreeMap<_, _> = keys.zip(destinations).collect();
        let mut matched = BTreeSet::new();
        let mut changes = Vec::new();
        for destination in destinations {
            let mut fields = Vec::new();
            let mut contributors = BTreeSet::new();
            let addresses = destination.addresses.iter();
            for address in addresses.filter_map(ContentAddress::position) {
                contributors.extend(self.addresses.get(&address).into_iter().flatten());
            }
            let mut completed = !contributors.is_empty();
            for counter in destination.counters() {
                let positions = self.positions(counter);
                matched.extend(positions.values().copied().flatten());
                let mut count = 0;
                while let Some(items) = positions.get(&(count + 1)) {
                    contributors.extend(*items);
                    count += 1;
                }
                if count == 0 {
                    continue;
                }
                let extent = destination.extent(&counter.field);
                completed |= extent.is_some_and(|extent| count >= extent);
                if count > destination.progress(&counter.field) {
                    let field = Field::Progress {
                        axis: counter.field.clone(),
                    };
                    let value = ItemValue::Count(count);
                    fields.push(FieldValue {
                        field,
                        value,
                        changed_at: None,
                    });
                }
            }
            matched.extend(&contributors);
            if destination.completed() {
                continue;
            }
            if completed {
                fields.push(FieldValue {
                    field: Field::Completed,
                    value: ItemValue::Flag(true),
                    changed_at: None,
                });
            }
            if !fields.is_empty() {
                changes.push(Change {
                    destination: destination.clone(),
                    ancestors: ancestors(&by_key, destination),
                    fields,
                    contributors: contributors
                        .into_iter()
                        .map(|index: usize| Contributor {
                            key: self.items[index].key.clone(),
                            title: self.items[index].title.clone(),
                        })
                        .collect(),
                });
            }
        }
        Plan {
            changes,
            unmatched: self.unmatched(&matched),
        }
    }

    fn positions(&self, counter: &ProgressCounter) -> BTreeMap<u32, &BTreeSet<usize>> {
        let Some(first) = Position::count(&counter.reference, &counter.axis, 1) else {
            return BTreeMap::new();
        };
        self.addresses
            .range(&first..)
            .take_while(|(position, _)| position.domain == first.domain)
            .filter_map(|(position, items)| {
                Some((position.start.to_integer().try_into().ok()?, items))
            })
            .collect()
    }

    // Episodes without a match are counted under the show that contains them.
    fn unmatched(&self, matched: &BTreeSet<usize>) -> Vec<Unmatched> {
        let keys = self.items.iter().map(|item| item.key.as_str());
        let by_key: BTreeMap<_, _> = keys.zip(0..).collect();
        let mut counts: BTreeMap<usize, i64> = BTreeMap::new();
        for (mut index, item) in self.items.iter().enumerate() {
            let counted = |counter: &ProgressCounter| item.progress(&counter.field) > 0;
            let watched = item.completed() || item.counters().any(counted);
            if !watched || matched.contains(&index) {
                continue;
            }
            let mut seen = BTreeSet::from([index]);
            while let Some(parent) = &self.items[index].parent
                && let Some(&parent) = by_key.get(parent.as_str())
                && seen.insert(parent)
            {
                index = parent;
            }
            *counts.entry(index).or_default() += 1;
        }
        let unmatched = counts.into_iter().map(|(index, count)| Unmatched {
            key: self.items[index].key.clone(),
            title: self.items[index].title.clone(),
            count,
        });
        unmatched.collect()
    }
}

// The titles that contain an item, outermost first.
fn ancestors<'a>(by_key: &BTreeMap<&'a str, &'a Item>, mut item: &'a Item) -> Vec<String> {
    let mut titles = Vec::new();
    let mut seen = BTreeSet::from([item.key.as_str()]);
    while let Some(parent) = item.parent.as_deref().and_then(|key| by_key.get(key))
        && seen.insert(&parent.key)
    {
        titles.push(parent.title.clone());
        item = parent;
    }
    titles.reverse();
    titles
}

fn completed_positions(item: &Item) -> Vec<Position> {
    let counted = item.counters().flat_map(|counter| {
        (1..=item.progress(&counter.field))
            .filter_map(|count| Position::count(&counter.reference, &counter.axis, count))
    });
    let whole = item.addresses.iter().filter(|_| item.completed());
    whole
        .filter_map(ContentAddress::position)
        .chain(counted)
        .collect()
}

#[cfg(test)]
mod tests {
    use trakkin_mappings_language::{EvaluationBudget, evaluate, parse};

    use super::*;
    use crate::models::catalog::{Extent, State};

    fn mappings(text: &str) -> Mappings {
        let document = parse(text).unwrap();
        let mut budget = EvaluationBudget::default();
        let meanings: Vec<_> = document
            .records()
            .iter()
            .map(|record| evaluate(record, &mut budget).unwrap())
            .collect();
        Mappings::new(&meanings)
    }

    fn completed(completed: bool) -> FieldValue {
        FieldValue {
            field: Field::Completed,
            value: ItemValue::Flag(completed),
            changed_at: None,
        }
    }

    fn progress(count: u32) -> FieldValue {
        FieldValue {
            field: Field::Progress {
                axis: "episode".to_owned(),
            },
            value: ItemValue::Count(count),
            changed_at: None,
        }
    }

    fn item(key: &str, addresses: &[&str], is_completed: bool) -> Item {
        let address = |&address: &&str| ContentAddress::Selection {
            selection: address.to_owned(),
        };
        Item {
            key: key.to_owned(),
            title: key.to_owned(),
            addresses: addresses.iter().map(address).collect(),
            state: Some(State {
                fields: vec![completed(is_completed)],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn episode(season: u32, episode: u32) -> Item {
        let address = format!("a://1 :: episode(season={season}, episode={episode})");
        Item {
            parent: Some("show".to_owned()),
            ..item(&format!("{season}-{episode}"), &[&address], true)
        }
    }

    fn counter(key: &str, reference: &str, count: u32, extent: u32) -> Item {
        Item {
            key: key.to_owned(),
            addresses: vec![ContentAddress::counter(reference, "episode", "episode")],
            extents: vec![Extent {
                axis: "episode".to_owned(),
                count: extent,
                complete: true,
            }],
            state: Some(State {
                fields: vec![progress(count), completed(false)],
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn completed_items_reach_their_counterparts_once() {
        let mappings = mappings(
            "a://1 <=> b://1\n\
             a://1 <=> b://2\n\
             c://1 <=> b://1\n\
             a://3 <=> b://3\n\
             a://4 <=> b://4\n",
        );
        let items = [
            item("both", &["a://1", "c://1"], true),
            item("done", &["a://3"], true),
            item("unwatched", &["a://4"], false),
            item("unmapped", &["a://5"], true),
            item("shared", &["d://6"], true),
        ];
        let destinations = [
            item("1", &["b://1"], false),
            item("3", &["b://3"], true),
            item("4", &["b://4"], false),
            item("6", &["b://6", "d://6"], false),
        ];

        let watched = Watched::new(&items, &mappings);
        assert_eq!(
            watched.missing_references(&destinations),
            ["a://1", "a://3", "a://5", "b://2", "c://1"]
        );
        let plan = watched.plan(&destinations);
        let changes: Vec<_> = plan
            .changes
            .iter()
            .map(|change| {
                (
                    change.contributors[0].key.as_str(),
                    change.destination.key.as_str(),
                )
            })
            .collect();
        assert_eq!(changes, [("both", "1"), ("shared", "6")]);
        assert_eq!(plan.unmatched.len(), 1);
        assert_eq!(plan.unmatched[0].key, "unmapped");
    }

    #[test]
    fn episodes_without_a_gap_become_progress() {
        let mappings = mappings(
            "a://1 :: episode(season=1, episode=1..3) <=> b://1 :: episode(episode=1..3)\n\
             a://1 :: episode(season=2, episode=1..12) <=> b://2 :: episode(episode=1..12)\n\
             a://1 :: episode(season=3, episode=1..12) <=> b://3 :: episode(episode=1..12)\n",
        );
        let mut items = vec![Item {
            key: "show".to_owned(),
            ..Default::default()
        }];
        items.extend([(1, 1), (1, 2), (1, 3)].map(|(s, e)| episode(s, e)));
        items.extend([(2, 1), (2, 2), (2, 4)].map(|(s, e)| episode(s, e)));
        items.extend([(3, 2), (4, 1), (4, 2)].map(|(s, e)| episode(s, e)));
        let destinations = [
            counter("first", "b://1", 2, 3),
            counter("second", "b://2", 1, 12),
            counter("third", "b://3", 0, 12),
        ];

        let plan = Watched::new(&items, &mappings).plan(&destinations);
        let changes: Vec<_> = plan
            .changes
            .iter()
            .map(|change| (change.destination.key.as_str(), change.fields.clone()))
            .collect();
        assert_eq!(
            changes,
            [
                ("first", vec![progress(3), completed(true)]),
                ("second", vec![progress(2)])
            ]
        );
        assert_eq!(plan.unmatched.len(), 1);
        assert_eq!(
            (plan.unmatched[0].key.as_str(), plan.unmatched[0].count),
            ("show", 2)
        );
    }

    #[test]
    fn progress_becomes_completed_episodes() {
        let mappings =
            mappings("a://1 :: episode(season=1, episode=1..3) <=> b://1 :: episode(episode=1..3)");
        let mut destinations = vec![Item {
            key: "show".to_owned(),
            title: "Show".to_owned(),
            ..Default::default()
        }];
        destinations.extend([1, 2, 3].map(|number| Item {
            state: None,
            ..episode(1, number)
        }));
        let plan = Watched::new(&[counter("first", "b://1", 2, 3)], &mappings).plan(&destinations);
        let changes: Vec<_> = plan
            .changes
            .iter()
            .map(|change| (change.destination.key.as_str(), change.ancestors.join(" ")))
            .collect();
        assert_eq!(
            changes,
            [("1-1", "Show".to_owned()), ("1-2", "Show".to_owned())]
        );
    }
}
