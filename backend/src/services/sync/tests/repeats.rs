use super::fixtures::{A, ANIME, B, TRACKER, decision_request, list_entry};
use crate::{
    models::{
        catalog::{ContentAddress, Field, FieldValue, Item, ItemValue as Value, Status},
        sync::{Lock, LockMode},
    },
    services::sync::{
        PreviewRequest, Resolver, Selected, Selection, plan,
        planner::{build_graph, plan_with_graph},
        policy,
    },
};

fn pass_entry(status: Status, completed: u32, progress: u32) -> Item {
    let mut entry = list_entry(progress, status);
    if completed > 0 {
        entry.state.as_mut().unwrap().fields.push(FieldValue {
            field: Field::Completions,
            value: Some(Value::Count(completed)),
            changed_at: None,
        });
    }
    entry
}

fn repeat_request() -> PreviewRequest {
    let mut request = decision_request();
    request.rules.start_repeats = true;
    request.selections.extend([
        Selected {
            data: Selection::Status,
            resolver: Resolver::Precedence,
        },
        Selected {
            data: Selection::Completions,
            resolver: Resolver::Maximum,
        },
    ]);
    request
}

#[test]
fn repeat_transitions_require_confirmed_matching_passes_and_explicit_review() {
    for progress in [0, 2] {
        let items = [
            (A, pass_entry(Status::Repeating, 2, progress)),
            (TRACKER, pass_entry(Status::Completed, 2, 12)),
        ];
        let mut request = repeat_request();
        let result = plan(&request, &items, []);
        let [write] = result.writes.as_slice() else {
            panic!("missing transition")
        };
        assert!(write.starts_repeat());
        assert!(write.needs_review());
        assert!(write.confirms_pass(&pass_entry(Status::Repeating, 2, progress)));
        assert!(!write.confirms_pass(&pass_entry(Status::Repeating, 3, progress)));
        assert!(!write.confirms_pass(&pass_entry(Status::Completed, 2, progress)));
        assert_eq!(write.fields.len(), 2);
        assert!(
            write
                .fields
                .iter()
                .any(|f| f.value == Some(Value::Count(progress)))
        );
        assert!(write.before.iter().any(|f| f.field == Field::Completions));
        assert!(write.fields.iter().all(|v| policy::allowed(
            &request.rules,
            items[1].1.state.as_ref(),
            v,
            write.starts_repeat()
        )));
        request.rules.start_repeats = false;
        request.rules.regress_status = true;
        assert!(plan(&request, &items, []).writes.is_empty());
    }
    let request = repeat_request();
    for (source, target) in [
        (
            pass_entry(Status::Repeating, 0, 2),
            pass_entry(Status::Completed, 1, 12),
        ),
        (
            pass_entry(Status::Repeating, 3, 2),
            pass_entry(Status::Completed, 2, 12),
        ),
        (
            pass_entry(Status::Repeating, 2, 3),
            pass_entry(Status::Repeating, 1, 1),
        ),
        (
            pass_entry(Status::Completed, 2, 12),
            pass_entry(Status::Repeating, 2, 1),
        ),
        (
            pass_entry(Status::Repeating, 1, 2),
            pass_entry(Status::Repeating, 1, 3),
        ),
    ] {
        assert!(
            plan(&request, &[(A, source), (TRACKER, target)], [])
                .writes
                .is_empty()
        );
    }
}

#[test]
fn an_active_pass_can_advance_and_finish_but_not_mix_previous_progress() {
    let request = repeat_request();
    let target = pass_entry(Status::Repeating, 1, 3);
    let active = pass_entry(Status::Repeating, 1, 4);
    let result = plan(
        &request,
        &[(A, active.clone()), (TRACKER, target.clone())],
        [],
    );
    assert_eq!(result.writes[0].fields.len(), 1);
    assert_eq!(result.writes[0].fields[0].value, Some(Value::Count(4)));
    let mixed = [
        (A, active),
        (B, pass_entry(Status::Completed, 1, 12)),
        (TRACKER, target.clone()),
    ];
    assert!(plan(&request, &mixed, []).writes.is_empty());
    let finished = [(A, pass_entry(Status::Completed, 2, 12)), (TRACKER, target)];
    let result = plan(&request, &finished, []);
    assert_eq!(result.writes[0].fields.len(), 3);
    let mut partial = request;
    partial
        .selections
        .retain(|s| s.data != Selection::Completions);
    assert!(plan(&partial, &finished, []).writes.is_empty());
}

#[test]
fn pass_changes_require_all_declared_counters_including_unchanged_ones() {
    let entry = |status, passes, progress, extra| {
        let mut entry = pass_entry(status, passes, progress);
        entry
            .addresses
            .push(ContentAddress::counter(ANIME, "extra", "extra"));
        if let Some(count) = extra {
            entry.state.as_mut().unwrap().fields.push(FieldValue {
                field: Field::Progress {
                    axis: "extra".into(),
                },
                value: Some(Value::Count(count)),
                changed_at: None,
            });
        }
        entry
    };
    for (from, to, passes, progress) in [
        (Status::Repeating, Status::Completed, 1, 2),
        (Status::Completed, Status::Repeating, 2, 12),
    ] {
        let source = entry(from, passes, progress, Some(3));
        let target = entry(to, 1, 5, None);
        let request = repeat_request();
        assert!(
            plan(&request, &[(A, source.clone()), (TRACKER, target)], [])
                .writes
                .is_empty()
        );
        let target = entry(to, 1, 5, Some(3));
        let result = plan(&request, &[(A, source), (TRACKER, target)], []);
        let [write] = result.writes.as_slice() else {
            panic!("expected a complete transition")
        };
        assert!(write.confirms_pass(&entry(from, passes, progress, Some(3))));
        assert!(!write.confirms_pass(&entry(from, passes, progress, None)));
        assert!(!write.confirms_pass(&entry(from, passes, progress, Some(0))));
    }
}

#[test]
fn a_locked_counter_blocks_the_entire_repeat_transition() {
    let items = [
        (A, pass_entry(Status::Repeating, 1, 1)),
        (TRACKER, pass_entry(Status::Completed, 1, 12)),
    ];
    let target = &items[1].1;
    for field in &target.state.as_ref().unwrap().fields[..2] {
        let lock = Lock {
            item_key: target.key.clone(),
            value: field.clone(),
            mode: LockMode::Permanent,
            baseline: None,
        };
        let locks = [((TRACKER, target.key.clone()), vec![lock])].into();
        let result = plan_with_graph(
            &repeat_request(),
            &items,
            &build_graph(&items, []),
            None,
            &locks,
        )
        .unwrap();
        assert!(result.writes.is_empty());
    }
}
