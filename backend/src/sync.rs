use std::collections::{BTreeMap, BTreeSet};

use trakkin_provider_sdk::Item;

use crate::mappings::Mappings;

pub struct Plan {
    pub changes: Vec<Change>,
    pub unmatched: Vec<Item>,
}

pub struct Change {
    pub item: Item,
    pub destination: Item,
}

pub fn plan(items: Vec<Item>, destinations: &[Item], mappings: &Mappings) -> Plan {
    let mut by_reference: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, item) in destinations.iter().enumerate() {
        for reference in &item.references {
            by_reference.entry(reference).or_default().push(index);
        }
    }

    let mut changes = Vec::new();
    let mut unmatched = Vec::new();
    for item in items.into_iter().filter(|item| item.completed) {
        let matches: BTreeSet<usize> = item
            .references
            .iter()
            .flat_map(|reference| {
                [reference]
                    .into_iter()
                    .chain(mappings.counterparts(reference))
            })
            .filter_map(|reference| by_reference.get(reference.as_str()))
            .flatten()
            .copied()
            .collect();
        if matches.is_empty() {
            unmatched.push(item);
            continue;
        }
        changes.extend(
            matches
                .into_iter()
                .map(|index| &destinations[index])
                .filter(|destination| !destination.completed)
                .map(|destination| Change {
                    item: item.clone(),
                    destination: destination.clone(),
                }),
        );
    }
    Plan { changes, unmatched }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, references: &[&str], completed: bool) -> Item {
        Item {
            key: key.to_owned(),
            title: key.to_owned(),
            references: references
                .iter()
                .map(|&reference| reference.to_owned())
                .collect(),
            completed,
        }
    }

    #[test]
    fn completed_items_reach_their_counterparts_once() {
        let mappings = Mappings::parse(
            "a://1 <=> b://1\n\
             a://1 <=> b://2\n\
             c://1 <=> b://1\n\
             a://3 <=> b://3\n\
             a://4 <=> b://4\n",
        )
        .unwrap();
        let items = vec![
            item("both", &["a://1", "c://1"], true),
            item("done", &["a://3"], true),
            item("unwatched", &["a://4"], false),
            item("unmapped", &["a://5"], true),
            item("shared", &["d://6"], true),
        ];
        let destinations = [
            item("1", &["b://1"], false),
            item("2", &["b://2"], false),
            item("3", &["b://3"], true),
            item("4", &["b://4"], false),
            item("6", &["b://6", "d://6"], false),
        ];

        let plan = plan(items, &destinations, &mappings);
        let changes: Vec<_> = plan
            .changes
            .iter()
            .map(|change| (change.item.key.as_str(), change.destination.key.as_str()))
            .collect();
        assert_eq!(changes, [("both", "1"), ("both", "2"), ("shared", "6")]);
        assert_eq!(plan.unmatched.len(), 1);
        assert_eq!(plan.unmatched[0].key, "unmapped");
    }
}
