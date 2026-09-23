use trakkin_mappings_language::parse;

use super::fixtures::{A, TRACKER, evaluated, plan};
use crate::{
    models::catalog::{ContentAddress, Extent, Field, FieldValue, Item, ItemValue as Value, State},
    services::sync::coverage::{Coverage, Graph},
};

#[test]
fn coverage_limits_fail_closed_even_after_reaching_a_destination() {
    let item = Item {
        key: "start".into(),
        addresses: vec![ContentAddress::reference("a://0")],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Value::Flag(true),
                changed_at: None,
            }],
            revision: None,
        }),
        ..Default::default()
    };
    let mut graph = Graph::default();
    for index in (0..131).rev() {
        let doc = parse(&format!("a://{index} => a://{}", index + 1)).unwrap();
        graph.mapping(&evaluated(&doc.records()[0]));
    }
    let mut coverage = Coverage::default();
    coverage.observe(&item, A).unwrap();
    assert!(graph.propagate(&mut coverage).is_err());
}

#[test]
fn collective_open_coverage_uses_an_observed_extent_for_numeric_progress() {
    let document = parse("source://work/a => {catalog://show/2 :: episode(episode=1..)}").unwrap();
    let mut graph = Graph::default();
    graph.mapping(&evaluated(&document.records()[0]));
    let completed = Item {
        key: "whole".into(),
        addresses: vec![ContentAddress::reference("source://work/a")],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Value::Flag(true),
                changed_at: None,
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut coverage = Coverage::default();
    coverage.observe(&completed, A).unwrap();
    graph.propagate(&mut coverage).unwrap();
    let mut target = Item {
        addresses: vec![ContentAddress::counter(
            "catalog://show/2",
            "episode",
            "episode",
        )],
        ..Default::default()
    };
    let counter = target.counters().next().unwrap().clone();
    assert!(coverage.progress(&target, &counter).is_none());
    target.extents.push(Extent {
        axis: "episode".into(),
        count: 6,
        complete: false,
    });
    assert_eq!(coverage.progress(&target, &counter).unwrap().count, 6);
}

#[test]
fn progress_flows_across_open_ranges_without_inventing_future_coverage() {
    let document = parse("tracker://run/a :: episode(episode=1..) <=> hub://run/1 :: episode(episode=1..)\n\nhub://run/1 :: episode(episode=1..) <=> catalog://show/2 :: episode(episode=1..)").unwrap();
    let records = document.records().iter().map(evaluated).collect::<Vec<_>>();
    let counter = |reference: &str, count: Option<u32>| Item {
        key: reference.into(),
        capability_profile: "show".into(),
        addresses: vec![
            ContentAddress::reference(reference),
            ContentAddress::counter(reference, "episode", "episode"),
        ],
        state: count.map(|n| State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Progress {
                    axis: "episode".into(),
                },
                value: Value::Count(n),
                changed_at: None,
            }],
            revision: None,
        }),
        ..Default::default()
    };
    let items = [
        (A, counter("tracker://run/a", Some(50))),
        (TRACKER, counter("catalog://show/2", None)),
    ];
    let result = plan(&items, &records);
    assert_eq!(result.writes.len(), 1);
    assert_eq!(result.writes[0].fields[0].value, Value::Count(50));
}

#[test]
fn whole_equivalence_does_not_align_alternative_counters() {
    const LEFT: &str = "reader.private://account-a/work";
    const RIGHT: &str = "reader.private://account-b/work";
    let whole = parse(&format!("{LEFT} <=> {RIGHT}")).unwrap();
    let identity = evaluated(&whole.records()[0]);
    let record = parse(&format!(
        "{LEFT} :: print(print=1..4) <=> [{RIGHT} :: audio(audio=3..4), {RIGHT} :: audio(audio=1..2)]"
    ))
    .unwrap();
    let ordered = evaluated(&record.records()[0]);
    let counter = |reference: &str, basis: &str, count| Item {
        key: reference.into(),
        addresses: vec![
            ContentAddress::reference(reference),
            ContentAddress::counter(reference, basis, "position"),
        ],
        extents: vec![Extent {
            axis: "position".into(),
            count: 4,
            complete: true,
        }],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Progress {
                    axis: "position".into(),
                },
                value: Value::Count(count),
                changed_at: None,
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    let items = [
        (A, counter(LEFT, "print", 1)),
        (TRACKER, counter(RIGHT, "audio", 0)),
    ];
    assert!(plan(&items, [&identity]).writes.is_empty());
    assert!(plan(&items, [&identity, &ordered]).writes.is_empty());
}
