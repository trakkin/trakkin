use std::collections::BTreeSet;

use super::fixtures::{A, ANIME, B, TRACKER, decision_request, evaluated, mappings};
use crate::{
    models::catalog::{ContentAddress, Extent, Field, Item, ItemValue as Value, ProgressCounter},
    services::sync::{
        FindingKind, PreviewRequest, ProgressCounting, Rules,
        content::{self, Matching},
        plan,
    },
    testing::{request, tracked, value},
};

#[test]
fn preview_merges_partial_libraries_through_an_explicit_mapping() {
    let episodes = (1..=12)
        .map(|number| format!("example.registry://episode/{number}"))
        .collect::<Vec<_>>();
    let record = evaluated(&format!(
        "[{}] <=> {ANIME} :: episode(episode=1..12)",
        episodes.join(", ")
    ));
    let mut items: Vec<_> = [(A, vec![1, 2, 3, 4, 5, 8]), (B, vec![5, 8, 9, 10])]
        .into_iter()
        .flat_map(|(source, numbers)| {
            numbers.into_iter().map(move |number| {
                (
                    source,
                    Item {
                        key: format!("library/{source}/{number}"),
                        capability_profile: "episode".into(),
                        addresses: vec![ContentAddress::reference(format!(
                            "example.registry://episode/{number}"
                        ))],
                        state: Some(tracked(vec![value(Field::Completed, Value::Flag(true))])),
                        ..Default::default()
                    },
                )
            })
        })
        .collect();
    items.push((
        TRACKER,
        Item {
            key: "42".into(),
            capability_profile: "anime".into(),
            title: "Fixture".into(),
            addresses: vec![
                ContentAddress::reference(ANIME),
                ContentAddress::counter(ANIME, "episode", "episode"),
            ],
            extents: vec![Extent {
                axis: "episode".into(),
                count: 12,
                complete: true,
            }],
            ..Default::default()
        },
    ));
    for (mode, expected) in [
        (ProgressCounting::Contiguous, 5),
        (ProgressCounting::Highest, 10),
        (ProgressCounting::Cumulative, 8),
    ] {
        let plan = plan(
            &PreviewRequest {
                progress_counting: mode,
                ..request([A, B], [TRACKER])
            },
            &items,
            [&record],
        );
        assert_eq!(plan.writes.len(), 1);
        assert_eq!(
            plan.writes[0].fields[0].value,
            Some(Value::Count(expected)),
            "{mode:?}"
        );
        assert_eq!(
            plan.writes[0]
                .contributors
                .iter()
                .map(|c| c.source)
                .collect::<BTreeSet<_>>(),
            BTreeSet::from([A, B])
        );
    }
}

#[test]
fn structural_addresses_match_without_mappings_unless_an_identifier_is_denied() {
    let item = |reference: Option<&str>, edition, completed| Item {
        key: "recording".into(),
        addresses: reference
            .into_iter()
            .map(ContentAddress::reference)
            .chain([ContentAddress::Selection {
                selection: format!(
                    "music.private://release/52 :: track(edition={edition}, disc=2, track=4)"
                ),
            }])
            .collect(),
        state: Some(tracked(vec![value(
            Field::Completed,
            Value::Flag(completed),
        )])),
        ..Item::default()
    };
    let request = request([A], [B]);
    let profiles = Default::default();
    let precedences = Default::default();
    let matching = Matching::new(&request, &profiles, &precedences);
    let mut items = [
        (A, item(None, "original", true)),
        (B, item(None, "original", false)),
    ];
    content::apply(mappings(&[]), &mut items, &matching).unwrap();
    assert_eq!(
        plan(&request, &items, []).writes[0].fields[0].value,
        Some(Value::Flag(true))
    );
    items[1].1 = item(None, "remaster", false);
    assert!(plan(&request, &items, []).writes.is_empty());
    let other = ContentAddress::reference("other.example://1");
    items[0].1.alternates.push(other.clone());
    items[1].1.addresses.push(other);
    assert!(!items[0].1.identity_roots().contains("other.example://1"));
    assert!(plan(&request, &items, []).writes.is_empty());

    let mut items = [
        (A, item(Some("local.private://entry/a"), "original", true)),
        (B, item(Some("local.private://entry/b"), "original", false)),
    ];
    let denied =
        mappings(&["# Distinct recordings\nlocal.private://entry/a !<=> local.private://entry/b"]);
    let (_, findings) = content::apply(denied, &mut items, &matching).unwrap();
    assert!(plan(&request, &items, []).writes.is_empty());
    let diagnostics = findings
        .groups()
        .filter(|(group, _)| group.kind == FindingKind::MappingDiagnostic);
    assert_eq!(diagnostics.count(), 2);
}

#[test]
fn structural_addresses_preserve_combined_and_partial_coverage() {
    const ROOT: &str = "audio.private://archive/collection";
    const LOCAL: &str = "local.private://tape/merged";
    const TARGET: &str = "tracker.private://work/recording";
    let reviewed = evaluated(&format!("{ROOT} :: track(track=1..2) <=> {TARGET} @2"));
    let request = PreviewRequest {
        rules: Rules {
            derive_status: false,
            ..Rules::default()
        },
        ..request([A], [B])
    };
    let item = |reference: &str, completed: Option<bool>| Item {
        key: reference.into(),
        addresses: vec![ContentAddress::reference(reference)],
        state: Some(tracked(vec![value(
            Field::Completed,
            completed.map(Value::Flag),
        )])),
        ..Default::default()
    };
    let items = [(A, item(LOCAL, Some(true))), (B, item(TARGET, None))];
    for (selector, complete) in [("1..2", true), ("1", false)] {
        let weight = if complete { " @2" } else { "" };
        let address = evaluated(&format!(
            "{LOCAL}{weight} <=> {ROOT} :: track(track={selector})"
        ));
        let result = plan(&request, &items, [&address, &reviewed]);
        assert_eq!(result.writes.len(), if complete { 1 } else { 0 });
        if complete {
            assert_eq!(result.writes[0].fields[0].value, Some(Value::Flag(true)));
        }
    }
}

#[test]
fn measured_progress_maps_exactly_before_rounding_to_destination_ticks() {
    let measured = |reference: &str, axis: &str, ticks: u32, scale: u32, total: u32| Item {
        key: reference.into(),
        addresses: vec![ContentAddress::Counter(ProgressCounter {
            reference: reference.into(),
            axis: axis.into(),
            field: "position".into(),
            ticks_per_unit: scale.try_into().unwrap(),
        })],
        extents: vec![Extent {
            axis: "position".into(),
            count: total,
            complete: true,
        }],
        state: Some(tracked(vec![value(
            Field::Progress {
                axis: "position".into(),
            },
            Value::Count(ticks),
        )])),
        ..Default::default()
    };
    let mut request = decision_request();
    request.rules.derive_status = false;
    let mapping =
        evaluated("source://1 :: share(share=1) @120 <=> reader://2 :: leaf(leaf=1..120)");
    let source = measured("source://1", "share", 1, 3, 3);
    for (scale, expected) in [(1, 40), (10, 400)] {
        let items = [
            (A, source.clone()),
            (
                TRACKER,
                measured("reader://2", "leaf", 0, scale, 120 * scale),
            ),
        ];
        assert!(plan(&request, &items, []).writes.is_empty());
        let preview = plan(&request, &items, [&mapping]);
        let write = &preview.writes[0];
        assert_eq!(write.fields[0].value, Some(Value::Count(expected)));
        let destination = write.progress_counters.first();
        assert_eq!(
            destination.map(|c| c.ticks_per_unit.get()),
            (scale > 1).then_some(scale)
        );
        let source = write
            .contributors
            .first()
            .unwrap()
            .progress_counter
            .as_ref()
            .unwrap();
        assert_eq!(
            (source.axis.as_str(), source.ticks_per_unit.get()),
            ("share", 3)
        );
    }
    let items = [
        (A, source),
        (TRACKER, measured("source://1", "share", 0, 100, 100)),
    ];
    let preview = plan(&request, &items, []);
    assert_eq!(preview.writes[0].fields[0].value, Some(Value::Count(33)));
    let items = [
        (A, measured("source://1", "share", 2, 3, 3)),
        (TRACKER, measured("source://1", "share", 0, 100, 50)),
    ];
    assert_eq!(
        plan(&request, &items, []).writes[0].fields[0].value,
        Some(Value::Count(50))
    );
}

#[test]
fn an_unfinished_series_does_not_imply_an_unwatched_episode() {
    let tracked = |completed: Option<bool>| {
        Some(tracked(vec![value(
            Field::Completed,
            completed.map(Value::Flag),
        )]))
    };
    let item = |reference: &str, episodes: Option<u32>, completed: Option<bool>| Item {
        key: reference.into(),
        addresses: std::iter::once(ContentAddress::reference(reference))
            .chain(episodes.map(|_| ContentAddress::counter(reference, "episode", "episode")))
            .collect(),
        extents: episodes
            .map(|count| Extent {
                axis: "episode".into(),
                count,
                complete: true,
            })
            .into_iter()
            .collect(),
        state: tracked(completed),
        ..Default::default()
    };
    let completion = |source: Item, destination: Item, mappings: &[&str]| {
        let meanings = mappings
            .iter()
            .map(|text| evaluated(text))
            .collect::<Vec<_>>();
        let preview = plan(
            &PreviewRequest {
                rules: Rules {
                    derive_status: false,
                    ..Default::default()
                },
                ..request([A], [TRACKER])
            },
            &[(A, source), (TRACKER, destination)],
            &meanings,
        );
        preview
            .writes
            .iter()
            .flat_map(|write| &write.fields)
            .find(|field| field.field == Field::Completed)
            .and_then(|field| field.value.clone())
    };
    let entry = || item("example.anime://media/1", Some(3), Some(true));
    let series = || item("example.tv://series/1", Some(3), None);
    let whole = "example.anime://media/1 <=> example.tv://series/1";
    let episodes = "example.anime://media/1 :: episode(episode=1..3) <=> example.tv://series/1 :: episode(episode=1..3)";
    assert_eq!(completion(entry(), series(), &[whole]), None);
    assert_eq!(
        completion(entry(), series(), &[whole, episodes]),
        Some(Value::Flag(true))
    );
    assert_eq!(
        completion(
            item("example.anime://media/2", None, Some(true)),
            item("example.tv://movie/2", None, None),
            &["example.anime://media/2 <=> example.tv://movie/2"],
        ),
        Some(Value::Flag(true))
    );
    let unfinished = || item("example.anime://media/1", Some(3), Some(false));
    assert_eq!(
        completion(unfinished(), series(), &[whole]),
        Some(Value::Flag(false))
    );
    assert_eq!(
        completion(
            unfinished(),
            item("example.tv://special/3", Some(1), None),
            &[
                "example.anime://media/1 :: episode(episode=3) <=> example.tv://special/3 :: episode(episode=1)"
            ],
        ),
        None
    );
}
