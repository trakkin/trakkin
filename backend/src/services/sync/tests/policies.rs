use super::fixtures::{A, B, TRACKER};
use crate::{
    models::{catalog::Field, sync::PolicyDraft},
    services::sync::{Channel, ProgressCounting, Resolver, Route, routes, validate_routes},
    testing::{route, selected},
};

#[test]
fn unattended_progress_cannot_reuse_a_lossy_prefix_in_either_order() {
    let draft = |source, destination, counting, review| PolicyDraft {
        name: "test".into(),
        enabled: true,
        review,
        route: Route {
            progress_counting: counting,
            ..route([source], [destination])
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
    let route = |source, destination, data| Route {
        channels: vec![selected(data, Resolver::Precedence)],
        ..route([source], [destination])
    };
    let side_effects = |native, selection| match (native, selection) {
        (B, Channel::Progress) => &[Channel::Completions][..],
        (A, Channel::Completions) => &[Channel::Progress][..],
        _ => &[],
    };
    let forward = route(A, B, Channel::Progress);
    let chain = route(B, TRACKER, Channel::Progress);
    assert!(validate_routes([(&forward, true), (&chain, true)], Some, side_effects).is_ok());
    let return_progress = route(B, A, Channel::Progress);
    assert!(
        validate_routes(
            [(&forward, true), (&return_progress, true)],
            Some,
            side_effects
        )
        .is_err()
    );
    let return_rating = route(B, A, Channel::Rating);
    assert!(
        validate_routes(
            [(&forward, true), (&return_rating, true)],
            Some,
            side_effects
        )
        .is_ok()
    );
    let return_completions = route(B, A, Channel::Completions);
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
