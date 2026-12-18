use super::fixtures::{A, TRACKER};
use crate::{
    models::catalog::{ContentAddress, Field, FieldValue, Item, ItemValue as Value, State},
    services::sync::{PreviewRequest, ProgressCounting, Rules, plan, policy},
};

fn match_independent_progress(roots: usize, repetitions: usize) {
    let items: Vec<_> = (1..=roots)
        .flat_map(|index| {
            let item = |source, count| {
                let reference = format!("example.tracker://media/{index}");
                (
                    source,
                    Item {
                        key: index.to_string(),
                        addresses: vec![
                            ContentAddress::reference(&reference),
                            ContentAddress::counter(&reference, "episode", "episode"),
                        ],
                        state: Some(State {
                            tracked: true,
                            revision: None,
                            fields: vec![FieldValue {
                                field: Field::Progress {
                                    axis: "episode".into(),
                                },
                                value: Some(Value::Count(count)),
                                changed_at: None,
                            }],
                        }),
                        ..Default::default()
                    },
                )
            };
            [item(A, 5), item(TRACKER, 1)]
        })
        .collect();
    for policy in 0..repetitions {
        let start = std::time::Instant::now();
        let preview = plan(
            &PreviewRequest {
                sources: vec![A],
                destinations: vec![TRACKER],
                memberships: Vec::new(),
                progress_counting: ProgressCounting::Contiguous,
                rules: Rules {
                    derive_status: false,
                    ..Default::default()
                },
                selections: policy::selections(),
            },
            &items,
            [],
        );
        assert_eq!(preview.writes.len(), roots);
        let contributors: usize = preview.writes.iter().map(|w| w.contributors.len()).sum();
        assert_eq!(contributors, roots);
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let memory = status
            .lines()
            .find(|line| line.starts_with("VmHWM:"))
            .unwrap_or_default();
        eprintln!(
            "policy={policy} roots={roots} contributors={contributors} elapsed={:?} {memory}",
            start.elapsed()
        );
    }
}

#[test]
fn matching_twenty_thousand_catalog_items_preserves_independent_progress() {
    match_independent_progress(10_000, 1);
}

#[test]
#[ignore = "large planner workload over overlapping policies"]
fn overlapping_policies_above_a_hundred_thousand_roots() {
    match_independent_progress(100_001, 2);
}
