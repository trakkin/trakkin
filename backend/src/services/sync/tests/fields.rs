use super::fixtures::{A, ANIME, B, TRACKER, list_entry, observed_item};
use crate::{
    models::catalog::{
        ContentAddress, Field, FieldValue, Item, ItemValue as Value, RatingScale, State, Status,
    },
    services::sync::{
        PreviewRequest, ProgressCounting, Resolver, Rules, Selected, Selection, plan, planner,
    },
};

#[test]
fn date_order_includes_unedited_instants_and_mixed_precision() {
    let mut target = list_entry(1, Status::Active);
    let start = FieldValue {
        field: Field::Started,
        value: Some(Value::Instant(86_400_000)),
        changed_at: None,
    };
    target.state.as_mut().unwrap().fields.push(start);
    let valid = |finish| {
        planner::dates_valid(
            &target,
            [&FieldValue {
                field: Field::Finished,
                value: finish,
                changed_at: None,
            }]
            .into_iter(),
        )
    };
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
        state: Some(State {
            tracked: true,
            revision: None,
            fields: vec![FieldValue {
                field: Field::Rating,
                value: Some(Value::Rating(rating.into())),
                changed_at: None,
            }],
        }),
        ..Default::default()
    };
    let items = [
        (A, item("A", "8", "10")),
        (B, item("B", "80", "100")),
        (TRACKER, item("Tracker", "0", "100")),
    ];
    let request = PreviewRequest {
        sources: vec![A, B],
        destinations: vec![TRACKER],
        memberships: Vec::new(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules {
            overwrite_ratings: true,
            ..Default::default()
        },
        selections: vec![Selected {
            data: Selection::Rating,
            resolver: Resolver::Unanimous,
        }],
    };
    let preview = plan(&request, &items, []);
    assert_eq!(
        preview.writes[0].fields[0].value,
        Some(Value::Rating("80".into()))
    );
    let mut bridge = item("B", "0", "10");
    let incoming = [(A, item("A", "84", "100")), (TRACKER, bridge.clone())];
    let first = plan(&request, &incoming, []);
    let proof = first.writes[0].contributors.first().unwrap().clone();
    assert!(proof.rounded);
    bridge.state.as_mut().unwrap().fields = first.writes[0].fields.clone();
    bridge.upstream.insert(Field::Rating, proof);
    let chained = plan(&request, &[(B, bridge), items[2].clone()], []);
    assert_eq!(
        chained.writes[0].fields[0].value,
        Some(Value::Rating("84".into()))
    );
    let blocked = PreviewRequest {
        rules: Rules::default(),
        ..request
    };
    assert!(plan(&blocked, &items, []).writes.is_empty());
}

#[test]
fn notes_preserve_text_and_guard_unknown_overwritten_and_cleared_values() {
    let note = |text: Option<&str>| FieldValue {
        field: Field::Note,
        value: text.map(|text| Value::Text(text.into())),
        changed_at: None,
    };
    let changes = |source: Vec<FieldValue>, destination: Vec<FieldValue>, clear| {
        let request = PreviewRequest {
            sources: vec![A],
            destinations: vec![B],
            memberships: Vec::new(),
            progress_counting: ProgressCounting::Contiguous,
            rules: Rules {
                clear_values: clear,
                ..Default::default()
            },
            selections: vec![Selected {
                data: Selection::Notes,
                resolver: Resolver::Unanimous,
            }],
        };
        plan(
            &request,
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
