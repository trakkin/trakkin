use super::fixtures::{A, B, evaluated, observed_item};
use crate::{
    models::catalog::{ContentAddress, Extent, Field, FieldValue, Item, ItemValue as Value},
    services::sync::{
        FindingKind, Preview, PreviewRequest, ProgressCounting, Resolver, Rules,
        coverage::{Coverage, Graph, address_unit},
        plan,
    },
    testing::{request, tracked, value},
};

fn completed_item(key: &str, address: ContentAddress) -> Item {
    Item {
        key: key.into(),
        addresses: vec![address],
        ..observed_item(vec![value(Field::Completed, Value::Flag(true))])
    }
}

#[test]
fn reversible_ranges_preserve_explicit_negative_evidence() {
    let state = |root: &str, position: u32, flag: bool, changed_at: i64| Item {
        key: root.into(),
        addresses: vec![ContentAddress::Selection {
            selection: format!("{root} :: step(step={position})"),
        }],
        state: Some(tracked(vec![FieldValue {
            changed_at: Some(changed_at),
            ..value(Field::Completed, Value::Flag(flag))
        }])),
        ..Default::default()
    };
    let a = state("a://1", 1, false, 20);
    for (from, to, shift, expected) in [
        ("1", "1", 1, true),
        ("1..2", "1..2", 1, true),
        ("1..2", "4..5", 4, true),
        ("1..", "4..", 4, true),
        ("1..2", "1..4", 1, false),
    ] {
        let mut left = format!("a://1 :: step(step={from})");
        if !expected {
            left.push_str(" @2");
        }
        let right = format!("b://2 :: step(step={to})");
        let b = state("b://2", shift, true, 10);
        for text in [
            format!("{left} <=> {right}"),
            format!("{right} <=> {left}"),
            format!("{left} => {right}"),
        ] {
            let mut graph = Graph::default();
            graph.mapping(&evaluated(&text));
            let mut yes = Coverage::default();
            let mut no = Coverage::default();
            yes.observe_completion(&b, B, A, false).unwrap();
            no.observe_completion(&a, A, B, true).unwrap();
            graph.propagate(&mut yes, false, false).unwrap();
            graph.propagate(&mut no, true, false).unwrap();
            for resolver in [Resolver::Precedence, Resolver::Latest, Resolver::Union] {
                let (positive, negative) = yes
                    .resolve(&no, &[A, B], resolver, &mut Default::default())
                    .unwrap();
                let lost = expected && resolver != Resolver::Union && text.contains("<=>");
                assert_eq!(negative.denied(&b).is_some(), lost, "{text} {resolver:?}");
                assert_eq!(
                    positive.complete(&b).is_some(),
                    !lost,
                    "{text} {resolver:?}"
                );
            }
        }
    }
}

#[test]
fn progress_on_a_long_series_reaches_the_end_of_a_mapping_chain() {
    let mut graph = Graph::default();
    let mut map = |text: &str| graph.mapping(&evaluated(text));
    map("a://1 :: step(step=1..500) <=> b://1 :: step(step=1..500)");
    map("b://1 :: step(step=500) => {c://1}");
    for index in (1..=24).rev() {
        map(&format!("c://{index} => c://{}", index + 1));
    }

    let mut coverage = Coverage::default();
    for position in 1..=500 {
        let item = completed_item(
            &position.to_string(),
            ContentAddress::Selection {
                selection: format!("a://1 :: step(step={position})"),
            },
        );
        coverage.observe(&item, A, B, false).unwrap();
    }
    graph.propagate(&mut coverage, false, true).unwrap();
    let target = Item {
        addresses: vec![ContentAddress::reference("c://25")],
        ..Default::default()
    };
    let contributors = coverage.complete(&target).unwrap();
    assert_eq!(contributors.len(), 1);
    assert_eq!(contributors.first().unwrap().item_key, "500");
}

#[test]
fn coverage_limits_fail_closed_even_after_reaching_a_destination() {
    let item = completed_item("start", ContentAddress::reference("a://0"));
    let mut graph = Graph::default();
    for index in (0..131).rev() {
        graph.mapping(&evaluated(&format!("a://{index} => a://{}", index + 1)));
    }
    let mut coverage = Coverage::default();
    coverage.observe(&item, A, B, false).unwrap();
    assert!(graph.propagate(&mut coverage, false, true).is_err());
}

#[test]
fn textual_coordinates_in_the_same_scope_are_distinct_positions() {
    let chapter = |edition: &str, label: &str| ContentAddress::Selection {
        selection: format!("archive://work/7 :: chapter(edition={edition}, chapter={label})"),
    };
    let first = chapter("printed", "prologue");
    let conflicts = |other| {
        let mut graph = Graph::default();
        graph.check_item(&Item {
            addresses: vec![first.clone(), other],
            ..Default::default()
        });
        let (_, conflicting) = graph.identity_component(address_unit(&first).unwrap());
        conflicting
    };
    assert!(conflicts(chapter("printed", "epilogue")));
    assert!(!conflicts(chapter("digital", "epilogue")));
}

#[test]
fn collective_open_coverage_uses_an_observed_extent_for_numeric_progress() {
    let mut graph = Graph::default();
    graph.mapping(&evaluated(
        "source://work/a => {catalog://show/2 :: episode(episode=1..)}",
    ));
    let completed = completed_item("whole", ContentAddress::reference("source://work/a"));
    let mut coverage = Coverage::default();
    coverage.observe(&completed, A, B, false).unwrap();
    graph.propagate(&mut coverage, false, true).unwrap();
    let mut target = Item {
        addresses: vec![ContentAddress::counter(
            "catalog://show/2",
            "episode",
            "episode",
        )],
        ..Default::default()
    };
    let counter = target.counters().next().unwrap().clone();
    assert!(
        coverage
            .progress(&target, &counter, ProgressCounting::Contiguous)
            .is_none()
    );
    target.extents.push(Extent {
        axis: "episode".into(),
        count: 6,
        complete: false,
    });
    assert_eq!(
        coverage
            .progress(&target, &counter, ProgressCounting::Contiguous)
            .unwrap()
            .count,
        6
    );
}

#[test]
fn progress_flows_across_open_ranges_without_inventing_future_coverage() {
    let records = [
        "tracker://run/a :: episode(episode=1..) <=> hub://run/1 :: episode(episode=1..)",
        "hub://run/1 :: episode(episode=1..) <=> catalog://show/2 :: episode(episode=1..)",
    ]
    .map(evaluated);
    let counter = |reference: &str, count: Option<u32>| Item {
        key: reference.into(),
        capability_profile: "show".into(),
        addresses: vec![
            ContentAddress::reference(reference),
            ContentAddress::counter(reference, "episode", "episode"),
        ],
        state: count.map(|n| {
            tracked(vec![value(
                Field::Progress {
                    axis: "episode".into(),
                },
                Value::Count(n),
            )])
        }),
        ..Default::default()
    };
    let items = [
        (A, counter("tracker://run/a", Some(50))),
        (B, counter("catalog://show/2", None)),
    ];
    let result = plan(&request([A], [B]), &items, &records);
    assert_eq!(result.writes.len(), 1);
    assert_eq!(result.writes[0].fields[0].value, Some(Value::Count(50)));
}

#[test]
fn whole_equivalence_does_not_align_alternative_counters() {
    const LEFT: &str = "reader.private://account-a/work";
    const RIGHT: &str = "reader.private://account-b/work";
    let identity = evaluated(&format!("{LEFT} <=> {RIGHT}"));
    let ordered = evaluated(&format!(
        "{LEFT} :: print(print=1..4) <=> [{RIGHT} :: audio(audio=3..4), {RIGHT} :: audio(audio=1..2)]"
    ));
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
        state: Some(tracked(vec![value(
            Field::Progress {
                axis: "position".into(),
            },
            Value::Count(count),
        )])),
        ..Default::default()
    };
    let items = [
        (A, counter(LEFT, "print", 1)),
        (B, counter(RIGHT, "audio", 0)),
    ];
    let mut request = PreviewRequest {
        rules: Rules {
            derive_status: false,
            ..Rules::default()
        },
        ..request([A], [B])
    };
    let unlinked = |preview: &Preview| {
        preview
            .findings
            .summaries()
            .any(|group| group.kind == FindingKind::NoDestinationMatch)
    };
    let result = plan(&request, &items, [&identity]);
    assert!(result.writes.is_empty());
    assert!(unlinked(&result));
    let mappings = [&identity, &ordered];
    let result = plan(&request, &items, mappings);
    assert!(result.writes.is_empty());
    assert!(!unlinked(&result));
    request.progress_counting = ProgressCounting::Highest;
    let result = plan(&request, &items, mappings);
    assert_eq!(result.writes[0].fields[0].value, Some(Value::Count(3)));
    request.progress_counting = ProgressCounting::Cumulative;
    let result = plan(&request, &items, mappings);
    assert_eq!(result.writes[0].fields[0].value, Some(Value::Count(1)));
}
