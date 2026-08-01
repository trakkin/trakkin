use std::{
    collections::{BTreeMap, BTreeSet},
    iter,
};

use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    Application,
    error::Error,
    mappings::{Mappings, Selection},
    models::catalog::{ContentAddress, Item, Source},
};

#[derive(Clone, Copy, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub source: Uuid,
    pub destination: Uuid,
}

pub struct Plan {
    pub changes: Vec<Change>,
    pub unmatched: Vec<Item>,
}

pub struct Change {
    pub item: Item,
    pub destination: Item,
}

pub struct Run {
    pub writes: Vec<Write>,
    pub unmatched: Vec<Item>,
}

pub struct Write {
    pub change: Change,
    pub error: Option<Error>,
}

pub async fn preview(application: &Application, route: Route) -> Result<Plan, Error> {
    let mappings = Mappings::load(&application.data_directory)?;
    let store = &application.catalog.store;
    let source = store.source(route.source).await?;
    let destination = store.source(route.destination).await?;
    let items = store.items(&source).await?;
    let destinations = store.items(&destination).await?;
    let Plan {
        mut changes,
        unmatched,
    } = plan(items, &destinations, &mappings);

    let references = unmatched
        .iter()
        .flat_map(|item| candidates(item, &mappings))
        .filter(|address| address.selector.is_none())
        .map(|address| address.reference)
        .collect::<BTreeSet<_>>();
    if references.is_empty() {
        return Ok(Plan { changes, unmatched });
    }
    let found = application
        .connections
        .lookup(
            destination.connection_id,
            destination.key,
            references.into_iter().collect(),
        )
        .await?;
    let additions = plan(unmatched, &found, &mappings);
    changes.extend(additions.changes);
    Ok(Plan {
        changes,
        unmatched: additions.unmatched,
    })
}

pub async fn run(application: &Application, route: Route) -> Result<Run, Error> {
    let destination = application.catalog.store.source(route.destination).await?;
    let plan = preview(application, route).await?;
    let mut writes = Vec::new();
    for change in plan.changes {
        let error = complete(application, &destination, &change).await.err();
        writes.push(Write { change, error });
    }
    Ok(Run {
        writes,
        unmatched: plan.unmatched,
    })
}

async fn complete(
    application: &Application,
    destination: &Source,
    change: &Change,
) -> Result<(), Error> {
    application
        .connections
        .complete_item(
            destination.connection_id,
            destination.key.clone(),
            change.destination.key.clone(),
        )
        .await?;
    let item = Item {
        completed: true,
        ..change.destination.clone()
    };
    Ok(application
        .catalog
        .store
        .record(destination.id, &item)
        .await?)
}

fn plan(items: Vec<Item>, destinations: &[Item], mappings: &Mappings) -> Plan {
    let mut by_address: BTreeMap<Selection, Vec<usize>> = BTreeMap::new();
    for (index, item) in destinations.iter().enumerate() {
        for address in item.addresses.iter().filter_map(ContentAddress::selected) {
            by_address.entry(address).or_default().push(index);
        }
    }

    let mut changes = Vec::new();
    let mut unmatched = Vec::new();
    for item in items.into_iter().filter(|item| item.completed) {
        let matches: BTreeSet<usize> = candidates(&item, mappings)
            .filter_map(|address| by_address.get(&address))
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

fn candidates(item: &Item, mappings: &Mappings) -> impl Iterator<Item = Selection> {
    let addresses = item.addresses.iter().filter_map(ContentAddress::selected);
    addresses.flat_map(|address| {
        let counterparts = mappings.counterparts(&address).collect::<Vec<_>>();
        iter::once(address).chain(counterparts)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, addresses: &[&str], completed: bool) -> Item {
        let address = |&address: &&str| ContentAddress::Selection {
            selection: address.to_owned(),
        };
        Item {
            key: key.to_owned(),
            title: key.to_owned(),
            addresses: addresses.iter().map(address).collect(),
            completed,
            ..Default::default()
        }
    }

    #[test]
    fn completed_items_reach_their_counterparts_once() {
        let mappings = Mappings::parse(
            "a://1 <=> b://1\n\
             a://1 <=> b://2\n\
             c://1 <=> b://1\n\
             a://3 <=> b://3\n\
             a://4 <=> b://4\n\
             a://7 :: episode(season=2, episode=1..12) <=> b://7 :: episode(episode=13..24)\n",
        )
        .unwrap();
        let items = vec![
            item("both", &["a://1", "c://1"], true),
            item("done", &["a://3"], true),
            item("unwatched", &["a://4"], false),
            item("unmapped", &["a://5"], true),
            item("shared", &["d://6"], true),
            item("episode", &["a://7 :: episode(season=2, episode=3)"], true),
        ];
        let destinations = [
            item("1", &["b://1"], false),
            item("2", &["b://2"], false),
            item("3", &["b://3"], true),
            item("4", &["b://4"], false),
            item("6", &["b://6", "d://6"], false),
            item("7", &["b://7 :: episode(episode=15)"], false),
        ];

        let plan = plan(items, &destinations, &mappings);
        let changes: Vec<_> = plan
            .changes
            .iter()
            .map(|change| (change.item.key.as_str(), change.destination.key.as_str()))
            .collect();
        assert_eq!(
            changes,
            [
                ("both", "1"),
                ("both", "2"),
                ("shared", "6"),
                ("episode", "7")
            ]
        );
        assert_eq!(plan.unmatched.len(), 1);
        assert_eq!(plan.unmatched[0].key, "unmapped");
    }
}
