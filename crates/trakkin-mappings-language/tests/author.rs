use trakkin_mappings_language::{
    Code, Composition, Limits, Location, Side, StatementForm, ValueForm, apply_form, parse_record,
    replace_statement,
};

#[test]
fn statement_format_rejects_invalid_programmatic_selections() {
    let mut statement = parse_record("a://1 => b://1", Limits::default())
        .unwrap()
        .statement()
        .clone();
    let left = statement.left.selections.pop().unwrap();
    assert_eq!(statement.format().unwrap_err().code, Code::Syntax);
    statement.left.selections = vec![left.clone(), left];
    assert_eq!(statement.format().unwrap_err().code, Code::Syntax);
    statement.left.selections.pop();
    statement.left.selections[0].weight = 0;
    assert_eq!(statement.format().unwrap_err().code, Code::Weight);
}

#[test]
fn replace_statement_preserves_exact_metadata() {
    let limits = Limits::default();
    let prefix = "\r\n   #  Exact rationale  \r\n\t#[source \"review:123\"]  \r\n";
    let source = format!("{prefix}  a://1 :: episode(n=1)\r\n  => b://1 :: episode(n=2)  \r\n\r\n");
    let replacement =
        parse_record(r#"a://1 :: episode(n={1}) => "b://two words""#, limits).unwrap();
    let edited = replace_statement(&source, replacement.statement(), limits).unwrap();
    assert_eq!(
        edited,
        format!("{prefix}  a://1 :: episode(n=1) => \"b://two words\"  \r\n\r\n")
    );
    assert_eq!(
        parse_record(&edited, limits).unwrap().assertion_id(),
        replacement.assertion_id()
    );
    let limit = Limits {
        bytes: source.len() - 1,
        ..limits
    };
    assert_eq!(
        replace_statement(&source, replacement.statement(), limit)
            .unwrap_err()
            .code,
        Code::Limit
    );
}

#[test]
fn replace_statement_attaches_to_comments_without_a_statement() {
    let limits = Limits::default();
    let replacement = parse_record("a://1 <=> b://1", limits).unwrap();
    assert_eq!(
        replace_statement("# Same release\n", replacement.statement(), limits).unwrap(),
        "# Same release\na://1 <=> b://1"
    );
    assert_eq!(
        replace_statement("a://1 <=>", replacement.statement(), limits)
            .unwrap_err()
            .code,
        Code::Syntax
    );
}

#[test]
fn forms_round_trip_statements_and_keep_metadata() {
    let limits = Limits::default();
    let original = concat!(
        "# Reviewed episode correspondence\n",
        "#[source \"https://example.test/series\"]\n",
        "a://work :: episode(episode=1..4, season={1, 2}) @slice(0..1/2) @2 => b://work :: episode(episode=3..)\n",
    );
    let record = parse_record(original, limits).unwrap();
    let mut form = StatementForm::from(record.statement());
    let roundtrip = parse_record(&apply_form(original, &form, limits).unwrap(), limits).unwrap();
    assert_eq!(record.authored_statement(), roundtrip.authored_statement());

    form.left.selections[0].target.clear();
    form.left.selections[0].predicates.clear();
    let changed = parse_record(&apply_form(original, &form, limits).unwrap(), limits).unwrap();
    assert_eq!(
        changed.authored_statement(),
        "a://work @slice(0/1..1/2) @2 => b://work :: episode(episode=3..)"
    );
    assert_eq!(changed.metadata(), record.metadata());
}

#[test]
fn forms_serialize_with_symbols_and_tagged_values() {
    let record = parse_record(
        "[a://1 :: episode(n=1..2), a://2] !=> b://1",
        Limits::default(),
    )
    .unwrap();
    let form = StatementForm::from(record.statement());
    let json = serde_json::to_value(&form).unwrap();
    assert_eq!(json["operator"], "!=>");
    assert_eq!(json["left"]["mode"], "ordered");
    assert_eq!(json["right"]["mode"], "single");
    assert_eq!(
        json["left"]["selections"][0]["predicates"][0],
        serde_json::json!({ "name": "n", "kind": "range", "lower": "1", "upper": "2" })
    );
    let parsed: StatementForm = serde_json::from_value(json).unwrap();
    assert_eq!(parsed, form);
    assert_eq!(parsed.left.mode, Composition::Ordered);
    assert!(
        serde_json::from_value::<StatementForm>(serde_json::json!({
            "operator": "<>", "left": { "mode": "single", "selections": [] },
            "right": { "mode": "single", "selections": [] }
        }))
        .is_err()
    );
}

#[test]
fn form_errors_name_the_selection_they_belong_to() {
    let limits = Limits::default();
    let record = parse_record("[a://1, a://2] <=> b://1", limits).unwrap();
    let form = StatementForm::from(record.statement());

    let mut weighted = form.clone();
    weighted.left.selections[1].weight = "0".into();
    let error = apply_form("", &weighted, limits).unwrap_err();
    assert_eq!(
        error.location,
        Some(Location {
            side: Side::Left,
            index: 1
        })
    );

    let mut sliced = form.clone();
    sliced.right.selections[0].start = "3/4".into();
    sliced.right.selections[0].end = "1/4".into();
    let error = apply_form("", &sliced, limits).unwrap_err();
    assert_eq!(
        error.location,
        Some(Location {
            side: Side::Right,
            index: 0
        })
    );

    let mut unpicked = form.clone();
    unpicked.right.selections[0].reference.clear();
    assert_eq!(
        apply_form("", &unpicked, limits).unwrap_err().message,
        "Choose an entry for every selection."
    );

    let mut single = form;
    single.left.mode = Composition::Single;
    assert_eq!(apply_form("", &single, limits).unwrap_err().location, None);
}

#[test]
fn records_locate_spans_inside_selections() {
    let record = parse_record(
        "# note\n[a://1, a://2 :: episode(n=1)] <=> b://1",
        Limits::default(),
    )
    .unwrap();
    let start = record.span().start + "# note\n[a://1, ".len();
    assert_eq!(
        record.locate(&(start..start + 6)),
        Some(Location {
            side: Side::Left,
            index: 1
        })
    );
    assert_eq!(record.locate(&record.statement_span()), None);
    let form = StatementForm::from(record.statement());
    assert!(matches!(
        form.left.selections[1].predicates[0].value,
        ValueForm::Exact { .. }
    ));
}
