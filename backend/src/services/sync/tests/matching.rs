use trakkin_mappings_language::parse;

use super::fixtures::{A, TRACKER, evaluated, plan};
use crate::models::catalog::{
    ContentAddress, Extent, Field, FieldValue, Item, ItemValue as Value, ProgressCounter, State,
};

#[test]
fn coordinate_only_content_matches_without_a_corpus() {
    let item = |edition, completed| Item {
        key: "recording".into(),
        addresses: vec![ContentAddress::Selection {
            selection: format!(
                "music.private://release/52 :: track(edition={edition}, disc=2, track=4)"
            ),
        }],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Value::Flag(completed),
                changed_at: None,
            }],
            ..State::default()
        }),
        ..Item::default()
    };
    let mut items = [
        (A, item("original", true)),
        (TRACKER, item("original", false)),
    ];
    assert_eq!(
        plan(&items, []).writes[0].fields[0].value,
        Value::Flag(true)
    );
    items[1].1 = item("remaster", false);
    assert!(plan(&items, []).writes.is_empty());
}

#[test]
fn structural_addresses_preserve_combined_and_partial_coverage() {
    const ROOT: &str = "audio.private://archive/collection";
    const LOCAL: &str = "local.private://tape/merged";
    const TARGET: &str = "tracker.private://work/recording";
    let record = parse(&format!("{ROOT} :: track(track=1..2) <=> {TARGET} @2")).unwrap();
    let reviewed = evaluated(&record.records()[0]);
    let item = |reference: &str, completed: bool| Item {
        key: reference.into(),
        addresses: vec![ContentAddress::reference(reference)],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Value::Flag(completed),
                changed_at: None,
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    let items = [(A, item(LOCAL, true)), (TRACKER, item(TARGET, false))];
    for (selector, complete) in [("1..2", true), ("1", false)] {
        let weight = if complete { " @2" } else { "" };
        let statement = parse(&format!(
            "{LOCAL}{weight} <=> {ROOT} :: track(track={selector})"
        ))
        .unwrap();
        let address = evaluated(&statement.records()[0]);
        let result = plan(&items, [&address, &reviewed]);
        assert_eq!(result.writes.len(), if complete { 1 } else { 0 });
        if complete {
            assert_eq!(result.writes[0].fields[0].value, Value::Flag(true));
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
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Progress {
                    axis: "position".into(),
                },
                value: Value::Count(ticks),
                changed_at: None,
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    let rule =
        parse("source://1 :: share(share=1) @120 <=> reader://2 :: leaf(leaf=1..120)").unwrap();
    let mapping = evaluated(&rule.records()[0]);
    let source = measured("source://1", "share", 1, 3, 3);
    for (scale, expected) in [(1, 40), (10, 400)] {
        let items = [
            (A, source.clone()),
            (
                TRACKER,
                measured("reader://2", "leaf", 0, scale, 120 * scale),
            ),
        ];
        assert!(plan(&items, []).writes.is_empty());
        let preview = plan(&items, [&mapping]);
        let write = &preview.writes[0];
        assert_eq!(write.fields[0].value, Value::Count(expected));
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
    let preview = plan(&items, []);
    assert_eq!(preview.writes[0].fields[0].value, Value::Count(33));
    let items = [
        (A, measured("source://1", "share", 2, 3, 3)),
        (TRACKER, measured("source://1", "share", 0, 100, 50)),
    ];
    assert_eq!(plan(&items, []).writes[0].fields[0].value, Value::Count(50));
}

#[test]
fn an_unfinished_series_does_not_imply_an_unwatched_episode() {
    let tracked = |completed: bool| {
        Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Value::Flag(completed),
                changed_at: None,
            }],
            ..Default::default()
        })
    };
    let item = |reference: &str, episodes: Option<u32>, completed: bool| Item {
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
            .map(|text| evaluated(&parse(text).unwrap().records()[0]))
            .collect::<Vec<_>>();
        let preview = plan(&[(A, source), (TRACKER, destination)], &meanings);
        preview
            .writes
            .iter()
            .flat_map(|write| &write.fields)
            .find(|field| field.field == Field::Completed)
            .map(|field| field.value.clone())
    };
    let entry = || item("example.anime://media/1", Some(3), true);
    let series = |completed| item("example.tv://series/1", Some(3), completed);
    let whole = "example.anime://media/1 <=> example.tv://series/1";
    let episodes = "example.anime://media/1 :: episode(episode=1..3) <=> example.tv://series/1 :: episode(episode=1..3)";
    assert_eq!(completion(entry(), series(false), &[whole]), None);
    assert_eq!(
        completion(entry(), series(false), &[whole, episodes]),
        Some(Value::Flag(true))
    );
    assert_eq!(
        completion(
            item("example.anime://media/2", None, true),
            item("example.tv://movie/2", None, false),
            &["example.anime://media/2 <=> example.tv://movie/2"],
        ),
        Some(Value::Flag(true))
    );
}

#[test]
fn episodes_without_a_match_are_counted_under_their_show() {
    let item = |key: &str, parent: Option<&str>, completed| Item {
        key: key.into(),
        title: format!("Title {key}"),
        parent: parent.map(Into::into),
        addresses: vec![ContentAddress::reference(format!(
            "example.tv://item/{key}"
        ))],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Value::Flag(completed),
                changed_at: None,
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    let items = [
        (A, item("show", None, false)),
        (A, item("season", Some("show"), false)),
        (A, item("1", Some("season"), true)),
        (A, item("2", Some("season"), true)),
        (A, item("3", Some("season"), false)),
        (A, item("4", Some("season"), true)),
        (A, item("film", None, true)),
        (TRACKER, item("4", None, false)),
    ];
    let result = plan(&items, []);
    assert_eq!(result.writes.len(), 1);
    assert_eq!(
        result
            .unmatched
            .iter()
            .map(|title| (title.key.as_str(), title.count))
            .collect::<Vec<_>>(),
        [("show", 2), ("film", 1)]
    );
}
