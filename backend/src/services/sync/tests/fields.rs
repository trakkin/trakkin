use super::fixtures::{A, ANIME, B, TRACKER};
use crate::{
    models::catalog::{
        ContentAddress, Field, FieldValue, Item, ItemValue as Value, RatingScale, State,
    },
    services::sync::{
        PreviewRequest, ProgressCounting, Resolver, Rules, Selected, Selection, plan,
    },
};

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
