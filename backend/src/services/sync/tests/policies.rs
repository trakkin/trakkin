use super::fixtures::{A, B, TRACKER};
use crate::{
    models::{
        catalog::Field,
        schedule::Schedule,
        sync::{PolicyDraft, routes},
    },
    services::sync::{PreviewRequest, ProgressCounting, Rules, policy, validate_routes},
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
    ] {
        assert_eq!(routes::compatible(input, output), expected);
    }
}

#[test]
fn policies_allow_chains_but_reject_cycles_and_aliases() {
    let request = |source, destination| PreviewRequest {
        sources: vec![source],
        destinations: vec![destination],
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules::default(),
        selections: policy::selections(),
    };
    let forward = request(A, B);
    let chain = request(B, TRACKER);
    assert!(validate_routes([(&forward, true), (&chain, true)], Some).is_ok());
    let return_progress = request(B, A);
    assert!(validate_routes([(&forward, true), (&return_progress, true)], Some).is_err());
    let competing = request(TRACKER, B);
    assert!(validate_routes([(&forward, true), (&competing, true)], Some).is_err());
    assert!(validate_routes([(&forward, true)], |_| Some(A)).is_err());
}
