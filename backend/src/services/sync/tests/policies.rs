use super::fixtures::{A, B, TRACKER};
use crate::{
    models::{catalog::Field, schedule::Schedule, sync::PolicyDraft},
    services::sync::{
        PreviewRequest, ProgressCounting, Resolver, Rules, Selected, Selection, policy, routes,
        validate_routes,
    },
};

#[test]
fn unattended_progress_cannot_reuse_a_lossy_prefix_in_either_order() {
    let draft = |source, destination, counting, review| PolicyDraft {
        name: "test".into(),
        enabled: true,
        review,
        schedule: Schedule::Manual,
        request: PreviewRequest {
            sources: vec![source],
            destinations: vec![destination],
            memberships: Vec::new(),
            progress_counting: counting,
            rules: Rules::default(),
            selections: policy::selections(),
        },
    };
    for mode in [ProgressCounting::Highest, ProgressCounting::Cumulative] {
        let producer = draft(A, B, mode, false);
        let mut consumer = draft(B, TRACKER, ProgressCounting::Contiguous, false);
        assert!(routes::validate_counting([&producer, &consumer], Some).is_err());
        assert!(routes::validate_counting([&consumer, &producer], Some).is_err());
        consumer.review = true;
        assert!(routes::validate_counting([&consumer, &producer], Some).is_ok());
    }
}

#[test]
fn channel_contract_requires_evidence_in_the_selected_direction() {
    let flag = Field::Completed;
    let counter = Field::Progress {
        axis: "episode".into(),
    };
    for (input, output, expected) in [
        (&flag, &flag, true),
        (&flag, &counter, true),
        (&counter, &counter, true),
        (&counter, &flag, false),
        (&Field::Completions, &flag, false),
        (&Field::Started, &Field::Finished, false),
        (&Field::Rating, &Field::Rating, true),
    ] {
        assert_eq!(
            routes::compatible(routes::channel(output).unwrap(), input, output),
            expected
        );
    }
}

#[test]
fn policies_allow_chains_but_reject_cycles_aliases_and_native_side_effect_feedback() {
    let request = |source, destination, data| PreviewRequest {
        sources: vec![source],
        destinations: vec![destination],
        memberships: Vec::new(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules::default(),
        selections: vec![Selected {
            data,
            resolver: Resolver::Precedence,
        }],
    };
    let side_effects = |native, selection| match (native, selection) {
        (B, Selection::Progress) => &[Selection::Completions][..],
        (A, Selection::Completions) => &[Selection::Progress][..],
        _ => &[],
    };
    let forward = request(A, B, Selection::Progress);
    let chain = request(B, TRACKER, Selection::Progress);
    assert!(validate_routes([(&forward, true), (&chain, true)], Some, side_effects).is_ok());
    let return_progress = request(B, A, Selection::Progress);
    assert!(
        validate_routes(
            [(&forward, true), (&return_progress, true)],
            Some,
            side_effects
        )
        .is_err()
    );
    let return_rating = request(B, A, Selection::Rating);
    assert!(
        validate_routes(
            [(&forward, true), (&return_rating, true)],
            Some,
            side_effects
        )
        .is_ok()
    );
    let return_completions = request(B, A, Selection::Completions);
    assert!(
        validate_routes(
            [(&forward, true), (&return_completions, true)],
            Some,
            side_effects
        )
        .is_err()
    );
    assert!(validate_routes([(&forward, true)], |_| Some(A), side_effects).is_err());
}
