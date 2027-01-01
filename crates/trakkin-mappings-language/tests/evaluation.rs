use num_bigint::BigInt;
use num_rational::BigRational;
use trakkin_mappings_language::{
    Alignment, Code, Comparison, Domain, EvaluationBudget, Meaning, NativeRef, Value,
    address_equivalence, compare_meanings, contradicts, evaluate, parse, parse_record,
    parse_selection,
};

fn meaning(statement: &str) -> Meaning {
    let parsed = parse(statement).unwrap();
    evaluate(&parsed.records()[0], &mut EvaluationBudget::default()).unwrap()
}

#[test]
fn fingerprints_of_meanings_never_change() {
    let cases = [
        (
            "example.a://media/100 <=> example.c://anime/200",
            "20719189866875cd95cc75ef6644a098024be961b30ab75e030abdda5ff19966",
        ),
        (
            "example.a://media/100 <=> {example.c://anime/200}",
            "b67884bba98df19271410cd307911dca21ad2baa20c3c34e8cae82adf2d1d6fb",
        ),
        (
            "b://b => a://a",
            "68bea6db2715d2bde900b7b8418b15cf7d92c4053e5911446f19dc58dd6fb684",
        ),
        (
            "a://a @3 <=> [b://b, b://c @2]",
            "04c2ab04c31d44573a645ee918105986ca17ff18e893cc04ad09838d79e1925d",
        ),
        (
            "[b://2, b://1] <=> [a://1, a://2]",
            "09791a64f1537e9d968878f34ee49e8c45f1a3ede2ada98b840d165aeb0cddb9",
        ),
        (
            "# Film and series are different works\na://a !<=> {b://b}",
            "e7d4bc8900a4677d32c8337b10cae781d69a26adc2d1faece544f9f9e0d5ca97",
        ),
    ];
    for (statement, hash) in cases {
        assert_eq!(meaning(statement).fingerprint().hex(), hash, "{statement}");
    }
    assert_ne!(
        meaning("a://a => b://b").fingerprint(),
        meaning("b://b => a://a").fingerprint()
    );
}

#[test]
fn alignment_matches_a_count_of_discrete_ticks() {
    let fraction = |n, d| BigRational::new(BigInt::from(n), BigInt::from(d));
    for total in 2..=8 {
        for l in 1..total {
            for r in 1..total {
                let input = format!(
                    "[a://1 @{l}, a://2 @{}] => [b://1 @{r}, b://2 @{}]",
                    total - l,
                    total - r
                );
                let binary = meaning(&input);
                let Alignment::Positional(fragments) = binary.alignment else {
                    panic!("not positional")
                };
                for tick in 0..total {
                    let (left_id, left_offset, left_weight) = if tick < l {
                        ("a://1", tick, l)
                    } else {
                        ("a://2", tick - l, total - l)
                    };
                    let (right_id, right_offset, right_weight) = if tick < r {
                        ("b://1", tick, r)
                    } else {
                        ("b://2", tick - r, total - r)
                    };
                    let left_center = fraction(2 * left_offset + 1, 2 * left_weight);
                    let right_center = fraction(2 * right_offset + 1, 2 * right_weight);
                    let fragment = fragments
                        .iter()
                        .find(|fragment| {
                            fragment.origin.domain == Domain::Id(left_id.parse().unwrap())
                                && fragment.origin.lower <= left_center
                                && &left_center < fragment.origin.upper.as_ref().unwrap()
                        })
                        .unwrap();
                    assert_eq!(
                        fragment.target.domain,
                        Domain::Id(right_id.parse().unwrap())
                    );
                    let ratio = (&left_center - &fragment.origin.lower)
                        / (fragment.origin.upper.as_ref().unwrap() - &fragment.origin.lower);
                    assert_eq!(
                        &fragment.target.lower
                            + ratio
                                * (fragment.target.upper.as_ref().unwrap()
                                    - &fragment.target.lower),
                        right_center
                    );
                }
            }
        }
    }
}

#[test]
fn slices_weights_and_modes_are_validated_and_reduced() {
    assert_eq!(
        meaning("[a://a @slice(0..1/2), a://a @slice(1/2..1)] => [b://b @slice(0..1/2), b://b @slice(1/2..1)]").fingerprint(),
        meaning("a://a => b://b").fingerprint()
    );
    assert_eq!(
        meaning("a://a @2 => [b://b, b://c]").fingerprint(),
        meaning("[a://a @slice(0..1/2), a://a @slice(1/2..1)] => [b://b, b://c]").fingerprint()
    );
    assert_eq!(
        meaning("a://a @2 <=> {b://b @2, b://c @2}").fingerprint(),
        meaning("a://a <=> {b://b, b://c}").fingerprint()
    );
    for (source, expected) in [
        ("a://a <=> [b://b, b://c]", Code::Extent),
        ("a://a @2 <=> {b://b, b://c}", Code::Weight),
        ("a://a => {b://b, b://b}", Code::Overlap),
        (
            "a://a => {b://b @slice(0..2/3), b://b @slice(1/3..1)}",
            Code::Overlap,
        ),
        ("a://a !=> b://b", Code::Metadata),
    ] {
        let document = parse(source).unwrap();
        assert_eq!(
            evaluate(&document.records()[0], &mut EvaluationBudget::default())
                .unwrap_err()
                .code,
            expected,
            "{source}"
        );
    }
}

#[test]
fn contradictions_are_exact_and_directional() {
    for (positive, negative, expected) in [
        ("a://a <=> b://b", "b://b !<=> a://a", true),
        ("a://a => b://b", "b://b !=> a://a", false),
        ("a://a => b://b", "a://a !<=> b://b", false),
        ("a://a <=> b://b", "{b://b} !=> a://a", true),
        ("{a://a} <=> {b://b}", "a://a !<=> b://b", false),
        ("{a://a} <=> {b://b}", "b://b !=> {a://a}", true),
        (
            "a://a @2 <=> [b://b, b://c]",
            "a://a @slice(0..1/2) !<=> b://b",
            true,
        ),
        (
            "a://a @2 => [b://b, b://c]",
            "a://a @slice(1/2..1) !=> b://b",
            false,
        ),
        (
            "a://a @2 => [b://b, b://c]",
            "[b://b, b://c] !=> a://a @2",
            false,
        ),
        (
            "a://a @2 => [b://b, b://c]",
            "a://a @slice(0..1/2) @2 !=> [b://b, b://c]",
            false,
        ),
        ("a://a => b://b", "a://a !=> {b://b, b://c}", false),
        ("a://a => b://b", "{a://a} !=> b://b", true),
    ] {
        let negative = format!("# Reviewed competing claims\n{negative}");
        assert_eq!(
            contradicts(&meaning(positive), &meaning(&negative)),
            expected,
            "{positive} vs {negative}"
        );
    }
}

#[test]
fn competing_alignments_are_diagnosed_without_disallowing_alternate_targets() {
    let original = meaning("a://a @3 => [b://b, b://c @2]");
    let different_alignment = meaning("a://a @2 => [b://b, b://c]");
    let collective = meaning("a://a => {b://b, b://c}");
    let alternate = meaning("a://a @2 => [b://d, b://e]");
    assert_eq!(
        compare_meanings(&original, &original),
        Comparison::DuplicateMeaning
    );
    assert_eq!(
        compare_meanings(&original, &different_alignment),
        Comparison::IncompatibleAlignment
    );
    assert_eq!(
        compare_meanings(&original, &collective),
        Comparison::OverlappingCoverage
    );
    assert_eq!(
        compare_meanings(&original, &alternate),
        Comparison::Distinct
    );
}

#[test]
fn bounded_preview_does_not_reset_its_interval_budget_between_records() {
    let document = parse("a://1 => b://1\n\na://2 => b://2\n").unwrap();
    let mut budget = EvaluationBudget::bounded(100, 5);
    evaluate(&document.records()[0], &mut budget).unwrap();
    let error = evaluate(&document.records()[1], &mut budget).unwrap_err();
    assert_eq!(error.code, Code::Limit);
}

#[test]
fn indexed_v1_meanings_round_trip_without_rounding_fractional_alignments() {
    for input in [
        "a://1 @3 <=> [b://1, b://2 @2]\n",
        "{a://1, a://2} => {b://1}\n",
        "# Distinct releases\nb://2 !<=> a://2\n",
        "a://series :: episode(episode=0..) @3 <=> b://show :: episode(season=1, episode=10..) @2\n",
    ] {
        let document = parse(input).unwrap();
        let evaluated = evaluate(&document.records()[0], &mut EvaluationBudget::default()).unwrap();
        let payload = evaluated.canonical_json();
        let decoded = Meaning::from_canonical_json(&payload).unwrap();
        assert_eq!(decoded.canonical_json(), payload);
        assert_eq!(decoded.fingerprint(), evaluated.fingerprint());
        let invalid = payload.replacen("0/1", "0/0", 1);
        assert!(Meaning::from_canonical_json(&invalid).is_none());
    }
}

#[test]
fn invalid_programmatic_addresses_report_diagnostics() {
    let mut selection = parse_selection("archive.private://work/3 :: section(section=2)").unwrap();
    let reference = "reader.private://local/combined"
        .parse::<NativeRef>()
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
