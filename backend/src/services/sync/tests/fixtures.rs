use trakkin_mappings_language::{EvaluationBudget, Meaning, Record, evaluate};
use uuid::Uuid;

use crate::{
    models::catalog::{ContentAddress, Field, FieldValue, Item, ItemValue as Value, State, Status},
    services::sync::{PreviewRequest, ProgressCounting, Rules, policy},
};

pub(super) const A: Uuid = Uuid::from_u128(1);
pub(super) const B: Uuid = Uuid::from_u128(2);
pub(super) const TRACKER: Uuid = Uuid::from_u128(3);
pub(super) const ANIME: &str = "example.tracker://media/42";

pub(super) fn evaluated(record: &Record) -> Meaning {
    evaluate(record, &mut EvaluationBudget::bounded(10_000, 10_000)).unwrap()
}

pub(super) fn decision_request() -> PreviewRequest {
    PreviewRequest {
        sources: vec![A, B],
        destinations: vec![TRACKER],
        memberships: Vec::new(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules {
            create_entries: true,
            derive_status: true,
            ..Default::default()
        },
        selections: policy::selections(),
    }
}

pub(super) fn list_entry(count: u32, status: Status) -> Item {
    Item {
        key: "media".into(),
        addresses: vec![
            ContentAddress::reference(ANIME),
            ContentAddress::counter(ANIME, "episode", "episode"),
        ],
        state: Some(State {
            tracked: true,
            revision: None,
            fields: vec![
                FieldValue {
                    field: Field::Progress {
                        axis: "episode".into(),
                    },
                    value: Some(Value::Count(count)),
                    changed_at: None,
                },
                FieldValue {
                    field: Field::Status,
                    value: Some(Value::Status(status)),
                    changed_at: None,
                },
            ],
        }),
        ..Default::default()
    }
}

pub(super) fn observed_item(fields: Vec<FieldValue>) -> Item {
    Item {
        key: "show".into(),
        addresses: vec![ContentAddress::reference(ANIME)],
        state: Some(State {
            tracked: true,
            fields,
            revision: None,
        }),
        ..Default::default()
    }
}

pub(super) fn membership(list: &str, member: bool) -> FieldValue {
    FieldValue {
        field: Field::Membership { list: list.into() },
        value: Some(Value::Flag(member)),
        changed_at: None,
    }
}
