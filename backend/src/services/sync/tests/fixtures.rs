use trakkin_mappings_language::{EvaluationBudget, Meaning, Record, evaluate};
use uuid::Uuid;

use crate::{
    models::{
        catalog::{ContentAddress, Field, FieldValue, Item, ItemValue as Value, State},
        sync::Route,
    },
    services::sync::{
        Plan,
        planner::{self, build_graph},
    },
};

pub(super) const A: Uuid = Uuid::from_u128(1);
pub(super) const TRACKER: Uuid = Uuid::from_u128(2);
pub(super) const ANIME: &str = "example.tracker://media/42";

pub(super) fn evaluated(record: &Record) -> Meaning {
    evaluate(record, &mut EvaluationBudget::bounded(10_000, 10_000)).unwrap()
}

pub(super) fn plan<'a>(
    items: &[(Uuid, Item)],
    mappings: impl IntoIterator<Item = &'a Meaning>,
) -> Plan {
    let route = Route {
        source: A,
        destination: TRACKER,
    };
    planner::plan(route, items, &build_graph(mappings), None).unwrap()
}

pub(super) fn list_entry(count: u32) -> Item {
    Item {
        key: "media".into(),
        addresses: vec![
            ContentAddress::reference(ANIME),
            ContentAddress::counter(ANIME, "episode", "episode"),
        ],
        state: Some(State {
            tracked: true,
            revision: None,
            fields: vec![FieldValue {
                field: Field::Progress {
                    axis: "episode".into(),
                },
                value: Value::Count(count),
                changed_at: None,
            }],
        }),
        ..Default::default()
    }
}
