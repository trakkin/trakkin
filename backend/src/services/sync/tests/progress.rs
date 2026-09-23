use super::fixtures::{A, ANIME, TRACKER, list_entry, plan};
use crate::models::{
    catalog::{ContentAddress, Extent, Field, FieldValue, Item, ItemValue as Value, State},
    sync::Operation,
};

#[test]
fn gaps_stop_progress() {
    for (positions, expected) in [(vec![2], 0), (vec![2, 3, 5], 0), (vec![1, 2, 4], 2)] {
        let mut items = positions
            .into_iter()
            .map(|position| {
                (
                    A,
                    Item {
                        key: position.to_string(),
                        addresses: vec![ContentAddress::Selection {
                            selection: format!("{ANIME} :: episode(episode={position})"),
                        }],
                        state: Some(State {
                            tracked: true,
                            revision: None,
                            fields: vec![FieldValue {
                                field: Field::Completed,
                                value: Value::Flag(true),
                                changed_at: None,
                            }],
                        }),
                        ..Default::default()
                    },
                )
            })
            .collect::<Vec<_>>();
        items.push((TRACKER, list_entry(8)));
        let result = plan(&items, []);
        assert!(result.writes.is_empty(), "{:?}", result.writes);
        let target = &mut items.last_mut().unwrap().1;
        *target = list_entry(0);
        target.state.as_mut().unwrap().tracked = false;
        let result = plan(&items, []);
        if expected == 0 {
            assert!(result.writes.is_empty());
        } else {
            assert_eq!(result.writes.len(), 1);
            assert_eq!(result.writes[0].operation, Operation::Create);
            assert_eq!(result.writes[0].fields[0].value, Value::Count(expected));
        }
    }
}

#[test]
fn projected_progress_only_advances_compatible_counters_and_extents_do_not_prove_completion() {
    let counter = |count, bound: bool| Item {
        key: "42".into(),
        addresses: std::iter::once(ContentAddress::reference(ANIME))
            .chain(bound.then(|| ContentAddress::counter(ANIME, "segment", "position")))
            .collect(),
        extents: vec![Extent {
            axis: "position".into(),
            count: 10,
            complete: true,
        }],
        state: Some(State {
            tracked: true,
            fields: vec![
                FieldValue {
                    field: Field::Progress {
                        axis: "position".into(),
                    },
                    value: Value::Count(count),
                    changed_at: None,
                },
                FieldValue {
                    field: Field::Completed,
                    value: Value::Flag(false),
                    changed_at: None,
                },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };
    let preview = |from, to| plan(&[(A, from), (TRACKER, to)], []);
    let advanced = preview(counter(10, true), counter(2, true));
    assert_eq!(advanced.writes.len(), 1);
    assert_eq!(advanced.writes[0].fields.len(), 1);
    assert_eq!(advanced.writes[0].fields[0].value, Value::Count(10));
    for (from, to) in [
        (counter(2, true), counter(10, true)),
        (counter(10, false), counter(2, true)),
        (counter(10, true), counter(2, false)),
    ] {
        assert!(preview(from, to).writes.is_empty());
    }
    let mut finished = counter(10, true);
    let state = finished.state.as_mut().unwrap();
    state.fields[1].value = Value::Flag(true);
    let mut unbound = counter(2, false);
    unbound
        .state
        .as_mut()
        .unwrap()
        .fields
        .retain(|field| field.field != Field::Completed);
    assert!(preview(finished, unbound).writes.is_empty());
}
