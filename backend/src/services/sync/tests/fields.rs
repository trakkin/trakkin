use super::fixtures::{A, ANIME, B, TRACKER, list_entry, observed_item};
use crate::{
    models::catalog::{
        ContentAddress, Field, FieldValue, Item, ItemValue as Value, RatingScale, Status,
    },
    services::sync::{Channel, Resolver, Route, Rules, plan, planner},
    testing::{route, selected, tracked, value},
};

#[test]
fn date_order_includes_unedited_instants_and_mixed_precision() {
    let mut target = list_entry(1, Status::Active);
    let start = value(Field::Started, Value::Instant(86_400_000));
    target.state.as_mut().unwrap().fields.push(start);
    let valid =
        |finish| planner::dates_valid(&target, [&value(Field::Finished, finish)].into_iter());
    assert!(!valid(Some(Value::Instant(86_399_999))));
    assert!(!valid(Some(Value::Date("1970-01-01".into()))));
    assert!(valid(Some(Value::Date("1970-01-02".into()))));
    assert!(valid(None));
}

#[test]
fn destinations_normalize_ratings_before_comparing_contributors() {
    let item = |key: &str, rating: &str, maximum: &str| Item {
        key: key.into(),
        addresses: vec![ContentAddress::reference(ANIME)],
        rating_scale: Some(RatingScale {
            minimum: "0".into(),
            minimum_exclusive: false,
            maximum: maximum.into(),
            step: "1".into(),
        }),
        state: Some(tracked(vec![value(
            Field::Rating,
            Value::Rating(rating.into()),
        )])),
        ..Default::default()
    };
    let items = [
        (A, item("A", "8", "10")),
        (B, item("B", "80", "100")),
        (TRACKER, item("Tracker", "0", "100")),
    ];
    let route = Route {
        rules: Rules {
            overwrite_ratings: true,
            ..Default::default()
        },
        channels: vec![selected(Channel::Rating, Resolver::Unanimous)],
        ..route([A, B], [TRACKER])
    };
    let preview = plan(&route, &items, []);
    assert_eq!(
        preview.writes[0].fields[0].value,
        Some(Value::Rating("80".into()))
    );
    let mut bridge = item("B", "0", "10");
    let incoming = [(A, item("A", "84", "100")), (TRACKER, bridge.clone())];
    let first = plan(&route, &incoming, []);
    let proof = first.writes[0].contributors.first().unwrap().clone();
    assert!(proof.rounded);
    bridge.state.as_mut().unwrap().fields = first.writes[0].fields.clone();
    bridge.upstream.insert(Field::Rating, proof);
    let chained = plan(&route, &[(B, bridge), items[2].clone()], []);
    assert_eq!(
        chained.writes[0].fields[0].value,
        Some(Value::Rating("84".into()))
    );
    let blocked = Route {
        rules: Rules::default(),
        ..route
    };
    assert!(plan(&blocked, &items, []).writes.is_empty());
}

#[test]
fn notes_preserve_text_and_guard_unknown_overwritten_and_cleared_values() {
    let note = |text: Option<&str>| value(Field::Note, text.map(|text| Value::Text(text.into())));
    let changes = |source: Vec<FieldValue>, destination: Vec<FieldValue>, clear| {
        let route = Route {
            rules: Rules {
                clear_values: clear,
                ..Default::default()
            },
            channels: vec![selected(Channel::Notes, Resolver::Unanimous)],
            ..route([A], [B])
        };
        plan(
            &route,
            &[(A, observed_item(source)), (B, observed_item(destination))],
            [],
        )
        .writes
    };
    let text = note(Some("  line one\nline two  "));
    assert!(changes(vec![], vec![text.clone()], true).is_empty());
    assert!(changes(vec![text.clone()], vec![], true).is_empty());
    assert!(changes(vec![note(None)], vec![text.clone()], false).is_empty());
    assert!(changes(vec![note(None)], vec![text.clone()], true)[0].needs_review());
    assert!(changes(vec![note(Some("another"))], vec![text.clone()], false)[0].needs_review());
    let add = changes(vec![text.clone()], vec![note(None)], false);
    assert_eq!(add[0].fields, [text]);
    assert!(!add[0].needs_review());
}
