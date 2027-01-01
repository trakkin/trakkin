use trakkin_mappings_language::{EvaluationBudget, Meaning, Polarity, evaluate, parse};
use uuid::Uuid;

use crate::{
    models::catalog::{ContentAddress, Field, FieldValue, Item, ItemValue as Value, Status},
    services::sync::{PreviewRequest, Rules},
    storage::mappings::ContentMappings,
    testing::{request, tracked, value},
};

pub(super) const A: Uuid = Uuid::from_u128(1);
pub(super) const B: Uuid = Uuid::from_u128(2);
pub(super) const TRACKER: Uuid = Uuid::from_u128(3);
pub(super) const ANIME: &str = "example.tracker://media/42";

pub(super) fn evaluated(statement: &str) -> Meaning {
    let document = parse(statement).unwrap();
    let mut budget = EvaluationBudget::bounded(10_000, 10_000);
    evaluate(&document.records()[0], &mut budget).unwrap()
}

pub(super) fn mappings(statements: &[&str]) -> ContentMappings {
    let (denials, meanings) = statements
        .iter()
        .map(|statement| evaluated(statement))
        .partition::<Vec<_>, _>(|meaning| meaning.operator.polarity == Polarity::Reject);
    ContentMappings {
        revision: String::new(),
        meanings: meanings.into_iter().map(Into::into).collect(),
        denials,
        diagnostics: Vec::new(),
        unavailable: Default::default(),
    }
}

pub(super) fn decision_request() -> PreviewRequest {
    PreviewRequest {
        rules: Rules {
            create_entries: true,
            derive_status: true,
            ..Default::default()
        },
        ..request([A, B], [TRACKER])
    }
}

pub(super) fn list_entry(count: u32, status: Status) -> Item {
    Item {
        key: "media".into(),
        addresses: vec![
            ContentAddress::reference(ANIME),
            ContentAddress::counter(ANIME, "episode", "episode"),
        ],
        state: Some(tracked(vec![
            value(
                Field::Progress {
                    axis: "episode".into(),
                },
                Value::Count(count),
            ),
            value(Field::Status, Value::Status(status)),
        ])),
        ..Default::default()
    }
}

pub(super) fn observed_item(fields: Vec<FieldValue>) -> Item {
    Item {
        key: "show".into(),
        addresses: vec![ContentAddress::reference(ANIME)],
        state: Some(tracked(fields)),
        ..Default::default()
    }
}

pub(super) fn membership(list: &str, member: bool) -> FieldValue {
    value(Field::Membership { list: list.into() }, Value::Flag(member))
}
