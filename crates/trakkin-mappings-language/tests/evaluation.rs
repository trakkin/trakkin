use num_bigint::BigInt;
use num_rational::BigRational;
use trakkin_mappings_language::{
    Alignment, Code, Comparison, EvaluationBudget, Meaning, compare_meanings, contradicts,
    evaluate, parse,
};

fn meaning(statement: &str) -> Meaning {
    let parsed = parse(statement).unwrap();
    evaluate(&parsed.records()[0], &mut EvaluationBudget::default()).unwrap()
}

#[test]
fn independent_golden_meanings() {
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
fn alignment_matches_an_independent_discrete_extent_oracle() {
    let fraction = |n, d| BigRational::new(BigInt::from(n), BigInt::from(d));
    for total in 2..=12 {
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
                            fragment.origin.domain
                                == trakkin_mappings_language::Domain::Id(left_id.parse().unwrap())
                                && fragment.origin.lower <= left_center
                                && &left_center < fragment.origin.upper.as_ref().unwrap()
                        })
                        .unwrap();
                    assert_eq!(
                        fragment.target.domain,
                        trakkin_mappings_language::Domain::Id(right_id.parse().unwrap())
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
fn slices_overlap_and_mode_validation() {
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
    use trakkin_mappings_language::Code;
    let document = trakkin_mappings_language::parse("a://1 => b://1\n\na://2 => b://2\n").unwrap();
    let mut budget = EvaluationBudget::bounded(100, 5);
    evaluate(&document.records()[0], &mut budget).unwrap();
    let error = evaluate(&document.records()[1], &mut budget).unwrap_err();
    assert_eq!(error.code, Code::Limit);
}

#[test]
fn catalogue_combined_episode_has_two_exact_half_intervals() {
    use trakkin_mappings_language::{Alignment, Domain, evaluate, parse};
    let case = &serde_json::json!({"mapping":"example.d://episode/456 @2 <=> [example.b://episode/42, example.b://episode/43]","whole":"example.d://episode/456","parts":["example.b://episode/42","example.b://episode/43"]});
    let doc = parse(case["mapping"].as_str().unwrap()).unwrap();
    let meaning = evaluate(&doc.records()[0], &mut EvaluationBudget::default()).unwrap();
    let Alignment::Positional(fragments) = meaning.alignment else {
        panic!("missing alignment")
    };
    assert_eq!(fragments.len(), 2);
    for (index, fragment) in fragments.iter().enumerate() {
        assert_eq!(
            fragment.origin.domain,
            Domain::Id(case["whole"].as_str().unwrap().parse().unwrap())
        );
        assert_eq!(
            fragment.target.domain,
            Domain::Id(case["parts"][index].as_str().unwrap().parse().unwrap())
        );
        assert_eq!(fragment.origin.lower.to_string(), ["0", "1/2"][index]);
        assert_eq!(
            fragment.origin.upper.as_ref().unwrap().to_string(),
            ["1/2", "1"][index]
        );
        assert_eq!(fragment.target.lower.to_string(), "0");
        assert_eq!(fragment.target.upper.as_ref().unwrap().to_string(), "1");
    }
}

#[test]
fn indexed_v1_meanings_round_trip_without_rounding_fractional_alignments() {
    use trakkin_mappings_language::{Meaning, evaluate, parse};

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
