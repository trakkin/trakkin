use super::fixtures::{A, ANIME, B, TRACKER, decision_request, list_entry};
use crate::{
    models::{
        catalog::{
            CapabilityProfile, ContentAddress, Extent, Field, FieldProfile, FieldValue, Item,
            ItemValue as Value, Profile, State, Status, WriteEffect,
        },
        sync::{Lock, LockMode, Operation, WriteEffects},
    },
    services::sync::{
        FindingKind, PreviewRequest, ProgressCounting, Resolver, Rules, Selected, Selection, plan,
        planner, policy,
    },
};

#[test]
fn a_counter_is_one_measurement_not_an_unreported_tail() {
    for (resolver, expected) in [
        (Resolver::Precedence, 2),
        (Resolver::Latest, 2),
        (Resolver::Union, 9),
    ] {
        let mut request = decision_request();
        request.rules.derive_status = false;
        request.selections = vec![Selected {
            data: Selection::Progress,
            resolver,
        }];
        let items = [
            (A, list_entry(2, Status::Active)),
            (B, list_entry(9, Status::Active)),
            (TRACKER, list_entry(0, Status::Active)),
        ];
        let preview = plan(&request, &items, []);
        let write = &preview.writes[0];
        assert_eq!(
            write.fields[0].value,
            Some(Value::Count(expected)),
            "{resolver:?}"
        );
        assert!(
            write
                .contributors
                .iter()
                .all(|proof| proof.observation.is_some()
                    && proof.destination_field == Some(write.fields[0].field.clone()))
        );
        assert_eq!(
            preview
                .findings
                .groups()
                .any(|(group, _)| group.kind == FindingKind::PrecedenceFallback),
            resolver == Resolver::Latest
        );
    }
}

#[test]
fn gaps_never_create_or_change_status_and_counting_is_explicit() {
    for (positions, expected) in [
        (vec![2], [0, 2, 1]),
        (vec![2, 3, 5], [0, 5, 3]),
        (vec![1, 2, 4], [2, 4, 3]),
    ] {
        let mut items = positions
            .into_iter()
            .map(|position| {
                (
                    A,
                    Item {
                        key: position.to_string(),
                        addresses: vec![ContentAddress::Selection {
                            selection: format!("{ANIME} :: episode(episode={position})"),
                        }],
                        state: Some(State {
                            tracked: true,
                            revision: None,
                            fields: vec![FieldValue {
                                field: Field::Completed,
                                value: Some(Value::Flag(true)),
                                changed_at: None,
                            }],
                        }),
                        ..Default::default()
                    },
                )
            })
            .collect::<Vec<_>>();
        items.push((TRACKER, list_entry(8, Status::Paused)));
        let mut request = decision_request();
        let result = plan(&request, &items, []);
        assert!(result.writes.is_empty(), "{:?}", result.writes);
        assert!(
            result
                .findings
                .groups()
                .any(|(summary, _)| summary.kind == FindingKind::ProgressGap)
        );
        let target = &mut items.last_mut().unwrap().1;
        *target = list_entry(0, Status::Planning);
        target.state.as_mut().unwrap().tracked = false;
        for (mode, count) in [
            ProgressCounting::Contiguous,
            ProgressCounting::Highest,
            ProgressCounting::Cumulative,
        ]
        .into_iter()
        .zip(expected)
        {
            request.progress_counting = mode;
            let preview = plan(&request, &items, []);
            if count == 0 {
                assert!(preview.writes.is_empty());
            } else {
                assert_eq!(preview.writes.len(), 1);
                assert_eq!(preview.writes[0].operation, Operation::Create);
                assert!(
                    preview.writes[0]
                        .fields
                        .iter()
                        .any(|value| value.value == Some(Value::Count(count)))
                );
            }
        }
    }
}

#[test]
fn disagreement_and_equal_progress_cannot_supply_inferred_status() {
    let mut request = decision_request();
    request.selections.push(Selected {
        data: Selection::Status,
        resolver: Resolver::Unanimous,
    });
    let items = [
        (A, list_entry(3, Status::Active)),
        (B, list_entry(3, Status::Dropped)),
        (TRACKER, list_entry(2, Status::Planning)),
    ];
    let preview = plan(&request, &items, []);
    assert_eq!(preview.writes.len(), 1);
    assert_eq!(preview.writes[0].fields.len(), 1);
    assert_eq!(preview.writes[0].fields[0].value, Some(Value::Count(3)));
    request.selections = policy::selections();
    assert!(
        plan(
            &request,
            &[
                (A, list_entry(3, Status::Active)),
                (TRACKER, list_entry(3, Status::Planning))
            ],
            []
        )
        .writes
        .is_empty()
    );
}

#[test]
fn projected_progress_only_advances_compatible_counters_and_extents_do_not_prove_completion() {
    let counter = |count, bound: bool| Item {
        key: "42".into(),
        addresses: std::iter::once(ContentAddress::reference(ANIME))
            .chain(bound.then(|| ContentAddress::counter(ANIME, "segment", "position")))
            .collect(),
        extents: vec![Extent {
            axis: "position".into(),
            count: 10,
            complete: true,
        }],
        state: Some(State {
            tracked: true,
            fields: vec![
                FieldValue {
                    field: Field::Progress {
                        axis: "position".into(),
                    },
                    value: Some(Value::Count(count)),
                    changed_at: None,
                },
                FieldValue {
                    field: Field::Status,
                    value: Some(Value::Status(Status::Active)),
                    changed_at: None,
                },
                FieldValue {
                    field: Field::Completed,
                    value: Some(Value::Flag(false)),
                    changed_at: None,
                },
            ],
            ..Default::default()
        }),
        ..Default::default()
    };
    let request = PreviewRequest {
        sources: vec![A],
        destinations: vec![B],
        memberships: Vec::new(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules {
            decrease_completions: true,
            ..Rules::default()
        },
        selections: policy::selections(),
    };
    let preview = |from, to| plan(&request, &[(A, from), (B, to)], []);
    let advanced = preview(counter(10, true), counter(2, true));
    assert_eq!(advanced.writes.len(), 1);
    assert_eq!(advanced.writes[0].fields.len(), 1);
    assert_eq!(advanced.writes[0].fields[0].value, Some(Value::Count(10)));
    for (from, to) in [
        (counter(2, true), counter(10, true)),
        (counter(10, false), counter(2, true)),
        (counter(10, true), counter(2, false)),
    ] {
        assert!(preview(from, to).writes.is_empty());
    }
    let mut finished = counter(10, true);
    let state = finished.state.as_mut().unwrap();
    state.fields[1].value = Some(Value::Status(Status::Completed));
    state.fields[2].value = Some(Value::Flag(true));
    let mut unbound = counter(2, false);
    unbound
        .state
        .as_mut()
        .unwrap()
        .fields
        .retain(|field| field.field != Field::Completed);
    let items = [(A, finished), (B, unbound)];
    assert!(plan(&request, &items, []).writes.is_empty());
    let explicit = plan(
        &PreviewRequest {
            memberships: Vec::new(),
            selections: vec![Selected {
                data: Selection::Status,
                resolver: Resolver::Precedence,
            }],
            ..request
        },
        &items,
        [],
    );
    assert_eq!(
        explicit.writes[0].fields[0].value,
        Some(Value::Status(Status::Completed))
    );
}

#[test]
fn inconsistent_aliases_never_promote_a_weaker_observation() {
    let episode = |key: &str, flag| Item {
        key: key.into(),
        addresses: vec![ContentAddress::Selection {
            selection: format!("{ANIME} :: episode(episode=1)"),
        }],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Some(Value::Flag(flag)),
                changed_at: None,
            }],
            ..Default::default()
        }),
        ..Item::default()
    };
    let mut items = [
        (A, episode("first", false)),
        (A, episode("alias", true)),
        (B, episode("second", true)),
        (TRACKER, list_entry(0, Status::Planning)),
    ];
    for resolver in [Resolver::Latest, Resolver::Precedence, Resolver::Union] {
        let mut request = decision_request();
        request.selections = vec![Selected {
            data: Selection::Progress,
            resolver,
        }];
        for _ in 0..2 {
            items.swap(0, 1);
            let preview = plan(&request, &items, []);
            assert!(
                preview.writes.is_empty(),
                "{resolver:?}: {:?}",
                preview.writes
            );
            assert!(
                preview
                    .findings
                    .groups()
                    .any(|(group, _)| group.kind == FindingKind::Conflict)
            );
        }
    }
}

#[test]
fn no_status_depends_on_a_locked_progress_advance() {
    let items = [
        (A, list_entry(5, Status::Active)),
        (TRACKER, list_entry(0, Status::Planning)),
    ];
    let mut request = decision_request();
    request.selections = vec![Selected {
        data: Selection::Progress,
        resolver: Resolver::Union,
    }];
    let graph = planner::build_graph(&items, []);
    let lock = Lock {
        item_key: "media".into(),
        mode: LockMode::Permanent,
        value: items[1].1.state.as_ref().unwrap().fields[0].clone(),
        baseline: None,
    };
    let locks =
        std::collections::BTreeMap::from([((TRACKER, lock.item_key.clone()), vec![lock.clone()])]);
    let preview = planner::plan_with_graph(&request, &items, &graph, None, &locks).unwrap();
    assert!(preview.writes.is_empty());
    assert!(
        preview
            .findings
            .groups()
            .any(|(group, _)| group.kind == FindingKind::Locked)
    );
    let effects = WriteEffects::new(None, [Selection::History, Selection::Progress], false);
    assert!(effects.blocked_by_lock(std::slice::from_ref(&lock), &[], true));
    assert!(effects.blocked_by_lock(std::slice::from_ref(&lock), &[], false));
    assert!(!effects.blocked_by_lock(
        std::slice::from_ref(&lock),
        std::slice::from_ref(&lock.value),
        true
    ));
}

#[test]
fn explicit_unwatched_units_win_by_precedence_or_comparable_time_but_not_union() {
    let reference = "example.registry://episode/1";
    let item = |title: &str, completed, changed_at| Item {
        key: title.into(),
        title: title.into(),
        addresses: vec![ContentAddress::reference(reference)],
        capability_profile: "episode".into(),
        state: Some(State {
            tracked: true,
            revision: None,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Some(Value::Flag(completed)),
                changed_at,
            }],
        }),
        ..Default::default()
    };
    for (resolver, changed_at, expected) in [
        (Resolver::Union, Some(200), Some(true)),
        (Resolver::Precedence, Some(200), Some(false)),
        (Resolver::Latest, Some(200), Some(true)),
        (Resolver::Latest, None, Some(false)),
    ] {
        let items = [
            (A, item("A", false, Some(100))),
            (B, item("B", true, changed_at)),
            (
                TRACKER,
                Item {
                    state: Some(State {
                        tracked: true,
                        ..Default::default()
                    }),
                    ..item("Destination", false, None)
                },
            ),
        ];
        let mut items = items;
        items[2].1.state.as_mut().unwrap().fields.push(FieldValue {
            field: Field::Completed,
            value: None,
            changed_at: None,
        });
        let preview = plan(
            &PreviewRequest {
                sources: vec![A, B],
                destinations: vec![TRACKER],
                memberships: Vec::new(),
                progress_counting: ProgressCounting::Contiguous,
                rules: Rules {
                    derive_status: false,
                    ..Default::default()
                },
                selections: vec![Selected {
                    data: Selection::Progress,
                    resolver,
                }],
            },
            &items,
            [],
        );
        assert_eq!(
            preview
                .writes
                .first()
                .and_then(|write| write.fields.first())
                .and_then(|field| match field.value {
                    Some(Value::Flag(flag)) => Some(flag),
                    _ => None,
                }),
            expected,
            "{resolver:?}"
        );
        assert_eq!(
            preview
                .findings
                .groups()
                .any(|(group, _)| group.kind == FindingKind::PrecedenceFallback),
            resolver == Resolver::Latest && changed_at.is_none()
        );
    }
}

#[test]
fn a_status_brings_the_known_watch_dates_for_services_that_would_enter_today() {
    const NOON: i64 = 1_646_136_000_000; // 2022-03-01
    const DAY: i64 = 86_400_000;
    let episode = |position: i64, dated: bool| Item {
        key: position.to_string(),
        addresses: vec![ContentAddress::Selection {
            selection: format!("{ANIME} :: episode(episode={position})"),
        }],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Some(Value::Flag(true)),
                changed_at: dated.then_some(NOON + (position - 1) * DAY),
            }],
            ..Default::default()
        }),
        ..Item::default()
    };
    let entry = |started: Option<&str>| {
        let mut entry = list_entry(0, Status::Planning);
        entry.extents = vec![Extent {
            axis: "episode".into(),
            count: 3,
            complete: true,
        }];
        entry.state.as_mut().unwrap().fields.extend(
            [(Field::Started, started), (Field::Finished, None)].map(|(field, day)| FieldValue {
                field,
                value: day.map(|day| Value::Date(day.into())),
                changed_at: None,
            }),
        );
        entry
    };
    let field = |field| FieldProfile {
        field,
        writable: true,
        clearable: false,
        list: None,
        note_limit: None,
        scale: None,
    };
    let profile = |affects: &[Selection]| Profile {
        capability_profiles: vec![CapabilityProfile {
            fields: vec![
                field(Field::Progress {
                    axis: "episode".into(),
                }),
                field(Field::Status),
                field(Field::Started),
                field(Field::Finished),
            ],
            id: String::new(),
            creatable: true,
            removable: false,
            append_history: false,
        }],
        maximum_writes: 1,
        write_effects: [(
            Selection::Status,
            WriteEffect {
                affects: affects.iter().copied().collect(),
                description: String::new(),
            },
        )]
        .into(),
        ..Profile::default()
    };
    let dates = |watched: &[(i64, bool)], entry: Item, affects: &[Selection]| {
        let mut items = watched
            .iter()
            .map(|&(position, dated)| (A, episode(position, dated)))
            .collect::<Vec<_>>();
        items.push((TRACKER, entry));
        let graph = planner::build_graph(&items, []);
        let profiles = [(TRACKER, profile(affects))].into();
        let preview = planner::plan_with_graph(
            &decision_request(),
            &items,
            &graph,
            Some(&profiles),
            &Default::default(),
        )
        .unwrap();
        let write = &preview.writes[0];
        let undated = write.undated().then(|| ("undated", String::new()));
        let dates = write
            .fields
            .iter()
            .filter_map(|value| match (&value.field, &value.value) {
                (Field::Started, Some(Value::Date(day))) => Some(("started", day.clone())),
                (Field::Finished, Some(Value::Date(day))) => Some(("finished", day.clone())),
                _ => None,
            });
        dates.chain(undated).collect::<Vec<_>>()
    };
    let started = || ("started", "2022-03-01".to_owned());
    let finished = || ("finished", "2022-03-03".to_owned());
    let whole = [(1, true), (2, true), (3, true)];
    let sets_dates = [Selection::Dates];
    assert_eq!(
        dates(&whole, entry(None), &sets_dates),
        [started(), finished()]
    );
    assert_eq!(dates(&whole[..2], entry(None), &sets_dates), [started()]);
    assert_eq!(
        dates(&whole, entry(Some("2022-02-01")), &sets_dates),
        [finished()]
    );
    assert_eq!(
        dates(
            &[(1, true), (2, false), (3, true)],
            entry(None),
            &sets_dates
        ),
        [("undated", String::new())]
    );
    assert!(dates(&whole, entry(None), &[]).is_empty());
}
