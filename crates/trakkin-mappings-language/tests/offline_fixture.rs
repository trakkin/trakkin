use trakkin_mappings_language::{
    EvaluationBudget, Meaning, check_unique_assertions, evaluate, parse,
};

#[test]
fn reviewed_records_round_trip_and_resolve_offline() {
    let source = include_str!("fixtures/reviewed.trk");
    let document = parse(source).unwrap();
    assert_eq!(document.format(), source);
    check_unique_assertions(document.records()).unwrap();
    for record in document.records() {
        let meaning = evaluate(record, &mut EvaluationBudget::default()).unwrap();
        let payload = meaning.canonical_json();
        assert_eq!(
            Meaning::from_canonical_json(&payload)
                .unwrap()
                .fingerprint(),
            meaning.fingerprint()
        );
    }
}
