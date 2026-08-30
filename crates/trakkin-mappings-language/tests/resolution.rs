use trakkin_mappings_language::{EvaluationBudget, Meaning, Resolution, evaluate, parse, resolve};

fn meaning(text: &str) -> Meaning {
    evaluate(
        &parse(&format!("# reviewed\n{text}")).unwrap().records()[0],
        &mut EvaluationBudget::default(),
    )
    .unwrap()
}

fn mixed(range: i64, denial: i64) -> Resolution {
    resolve(
        [
            (
                range,
                meaning(
                    "a://s :: episode(order=aired,episode=1..) <=> b://s :: episode(episode=11..)",
                ),
            ),
            (
                9,
                meaning("a://s :: episode(order=aired,episode=7) <=> a://7"),
            ),
            (9, meaning("b://17 <=> b://s :: episode(episode=17)")),
            (
                9,
                meaning("a://7 <=> a://s :: episode(order=dvd,episode=1)"),
            ),
            (
                5,
                meaning("a://s :: episode(order=dvd,episode=1) <=> b://17"),
            ),
            (denial, meaning("b://17 !<=> a://7")),
        ],
        1000,
    )
    .unwrap()
}

#[test]
fn veto_splits_only_the_corresponding_window_and_closes_alternate_paths() {
    let result = mixed(2, 1);
    assert!(result.disputed.is_empty());
    let parts = &result.effective[0].as_ref().unwrap().left;
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].upper.as_ref().unwrap().to_string(), "7");
    assert_eq!(parts[1].lower.to_string(), "8");
    assert!(parts[1].upper.is_none());
    assert!(result.effective[1..4].iter().all(Option::is_some));
    assert!(result.effective[4].is_none());
}

#[test]
fn resolve_priority_after_translation_and_make_ties_non_bypassable() {
    let result = mixed(1, 2);
    assert!(result.effective[5].is_none());
    assert_eq!(result.effective[0].as_ref().unwrap().left.len(), 1);
    let result = mixed(1, 1);
    assert_eq!(result.disputed.into_iter().collect::<Vec<_>>(), [0, 5]);
    assert!(result.effective[4].is_none());
    assert!(result.effective[5].is_some());
}

#[test]
fn reversed_range_veto_cuts_direct_id_pair_but_not_other_editions() {
    let result = resolve([
        (1, meaning("a://7 <=> b://17")),
        (3, meaning("a://7 <=> a://s :: track(edition=original,track=7)")),
        (3, meaning("b://17 <=> b://s :: track(track=17)")),
        (0, meaning("b://s :: track(track=11..22) !<=> a://s :: track(edition=original,track=1..12)")),
        (1, meaning("a://s :: track(edition=remaster,track=1..12) <=> b://s :: track(track=11..22)")),
    ], 1000).unwrap();
    assert!(result.effective[0].is_none());
    assert_eq!(result.effective[4].as_ref().unwrap().left.len(), 1);
}

#[test]
fn an_equal_priority_dispute_cannot_be_decided_by_a_lower_fallback() {
    let result = resolve(
        [
            (3, meaning("a://1 <=> b://2")),
            (2, meaning("a://1 !<=> b://2")),
            (2, meaning("a://1 <=> b://2")),
            (1, meaning("a://1 <=> c://3")),
        ],
        100,
    )
    .unwrap();
    assert_eq!(result.disputed.into_iter().collect::<Vec<_>>(), [1, 2]);
    assert_eq!(
        result
            .effective
            .iter()
            .map(Option::is_some)
            .collect::<Vec<_>>(),
        [false, true, false, true]
    );
}

#[test]
fn coverage_does_not_prove_identity() {
    for text in [
        "a://7 @2 <=> [b://1, b://2]",
        "a://7 => b://1",
        "a://7 <=> {b://1}",
    ] {
        let coverage = meaning(text);
        assert!(!coverage.exact());
        let resolved = resolve([(0, meaning("a://7 !<=> b://1")), (1, coverage)], 100).unwrap();
        assert!(resolved.effective.iter().all(Option::is_some));
    }
}
