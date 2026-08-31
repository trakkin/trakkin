use trakkin_mappings_language::{
    Code, EvaluationBudget, Value, address_equivalence, evaluate, parse_record, parse_selection,
};

#[test]
fn invalid_programmatic_addresses_report_diagnostics() {
    let mut selection = parse_selection("archive.private://work/3 :: section(section=2)").unwrap();
    let reference = "reader.private://local/combined"
        .parse::<trakkin_mappings_language::NativeRef>()
        .unwrap();
    selection.weight = 0;
    let error = address_equivalence(
        reference.clone(),
        &selection,
        &mut EvaluationBudget::default(),
    )
    .unwrap_err();
    assert_eq!(error.code, Code::Weight);
    selection.weight = 1;
    selection
        .selector
        .as_mut()
        .unwrap()
        .predicates
        .values_mut()
        .next()
        .unwrap()
        .value = Value::Set(Vec::new());
    let error =
        address_equivalence(reference, &selection, &mut EvaluationBudget::default()).unwrap_err();
    assert_eq!(error.code, Code::Empty);
}

#[test]
fn a_standalone_address_of_multiple_units_aligns_like_an_authored_mapping() {
    let address = "archive.private://work/3 :: section(section=2..4)";
    let native = "reader.private://local/combined";
    let selection = parse_selection(address).unwrap();
    let mut budget = EvaluationBudget::default();
    let actual = address_equivalence(native.parse().unwrap(), &selection, &mut budget).unwrap();
    let record = parse_record(&format!("{native} @3 <=> {address}"), Default::default()).unwrap();
    assert_eq!(actual, evaluate(&record, &mut budget).unwrap());
}
