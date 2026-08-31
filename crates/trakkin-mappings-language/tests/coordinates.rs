use num_rational::BigRational;
use trakkin_mappings_language::{
    Alignment, Code, Comparison, Domain, EvaluationBudget, Meaning, compare_meanings, contradicts,
    evaluate, exact_coordinate, parse_record, parse_selection,
};

fn evaluate_text(text: &str) -> Result<Meaning, trakkin_mappings_language::Diagnostic> {
    evaluate(
        &parse_record(text, Default::default())?,
        &mut EvaluationBudget::bounded(100, 100),
    )
}

fn n(v: i64) -> BigRational {
    BigRational::from_integer(v.into())
}

#[test]
fn segmented_ranges_are_compact_and_share_the_exact_coordinate_domain() {
    let source = "reader.private://work/42 :: part(view=printed, book=3, part=";
    let result = evaluate_text(&format!(
        "{source}-1..1000000000) <=> b://work :: part(part=0..1000000001)"
    ))
    .unwrap();
    assert_eq!(result.left.len(), 1);
    assert_eq!(result.left[0].lower, n(-1));
    assert_eq!(result.left[0].upper, Some(n(1000000001)));
    for ordinal in [-1, 0, 1, 1000000000] {
        let unit =
            exact_coordinate(&parse_selection(&format!("{source}{ordinal})")).unwrap()).unwrap();
        assert!(result.left[0].contains(&unit));
        assert_eq!(unit.lower, n(ordinal));
        assert_eq!(unit.upper, Some(n(ordinal + 1)));
    }
    assert!(matches!(result.left[0].domain, Domain::Axis { .. }));
    assert!(exact_coordinate(&parse_selection(&format!("{source}4..6)")).unwrap()).is_err());
    assert!(matches!(
        exact_coordinate(&parse_selection("a://1 :: part(part=prologue)").unwrap())
            .unwrap()
            .domain,
        Domain::Point { .. }
    ));
}

#[test]
fn sets_follow_numeric_order_and_expand_to_intervals() {
    let m = evaluate_text("a://a :: part(book=2, part={10, -1, 2}) => b://b :: part(part=1..3)")
        .unwrap();
    let Alignment::Positional(fragments) = m.alignment else {
        panic!("not positional")
    };
    assert_eq!(
        fragments
            .iter()
            .map(|f| f.origin.lower.clone())
            .collect::<Vec<_>>(),
        [n(-1), n(2), n(10)]
    );
    assert_eq!(
        fragments
            .iter()
            .map(|f| f.target.lower.clone())
            .collect::<Vec<_>>(),
        [n(1), n(2), n(3)]
    );
}

#[test]
fn weighted_open_alignment_matches_a_tick_oracle() {
    for prefix in 1..=4 {
        for left_weight in 1..=4 {
            for right_weight in 1..=4 {
                let m = evaluate_text(&format!("a://a :: part(part=-2..) @{left_weight} => [b://b :: part(book=1, part=1..{prefix}), b://b :: part(book=2, part=3..) @{right_weight}]")).unwrap();
                let Alignment::Positional(fragments) = m.alignment else {
                    panic!("not positional")
                };
                assert_eq!(fragments.len(), 2);
                for tick in 0..40 {
                    let tick_center = BigRational::new((tick * 2 + 1).into(), 2.into());
                    let point = n(-2) + &tick_center / n(left_weight);
                    let expected = if tick < prefix {
                        n(1) + tick_center
                    } else {
                        n(3) + (tick_center - n(prefix)) / n(right_weight)
                    };
                    let fragment = fragments
                        .iter()
                        .find(|f| {
                            point >= f.origin.lower
                                && f.origin.upper.as_ref().is_none_or(|end| &point < end)
                        })
                        .unwrap();
                    assert_eq!(fragment.map(&point), expected);
                }
            }
        }
    }
}

#[test]
fn validates_open_alignment_and_compares_coverage_to_infinity() {
    for (statement, code) in [
        ("a://a :: part(part=1..) => b://1", Code::Extent),
        (
            "[a://a :: part(part=1..),a://else] => b://b :: part(part=1..)",
            Code::Extent,
        ),
        (
            "{a://a :: part(part=1..),a://a :: part(part=1000000)} => b://1",
            Code::Overlap,
        ),
        ("a://a :: part(part=1..) @slice(0..1) => b://1", Code::Slice),
    ] {
        assert_eq!(
            evaluate_text(statement).unwrap_err().code,
            code,
            "{statement}"
        );
    }
    assert!(evaluate_text("{a://a :: part(part=1..),a://a :: part(part=0)} => b://1").is_ok());
    let broad = evaluate_text("a://a :: part(part=1..) <=> b://b :: part(part=2..)").unwrap();
    let narrow = evaluate_text(
        "# Different works\na://a :: part(part=10..12) !<=> b://b :: part(part=11..13)",
    )
    .unwrap();
    let tail =
        evaluate_text("# Different works\nb://b :: part(part=11..) !<=> a://a :: part(part=10..)")
            .unwrap();
    assert!(contradicts(&broad, &narrow));
    assert!(contradicts(&broad, &tail));
    let changed = evaluate_text("a://a :: part(part=1..) @2 <=> b://b :: part(part=2..)").unwrap();
    assert_eq!(
        compare_meanings(&broad, &changed),
        Comparison::IncompatibleAlignment
    );
}
