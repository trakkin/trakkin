use super::fixtures::{A, ANIME, B, TRACKER, membership, observed_item};
use crate::{
    models::{
        catalog::{
            CapabilityProfile, ContentAddress, Field, FieldProfile, FieldValue, ItemValue as Value,
            ListProfile, Profile, WriteEffect,
        },
        schedule::Schedule,
        sync::{Lock, LockMode, MembershipRoute, PolicyDraft, WriteEffects},
    },
    services::sync::{
        PreviewRequest, ProgressCounting, Rules, Selection, acquire, coverage::Graph, plan, policy,
        routes, validate_routes,
    },
};

fn membership_request(mirror: bool) -> PreviewRequest {
    PreviewRequest {
        sources: vec![A],
        destinations: vec![B],
        selections: vec![],
        memberships: vec![MembershipRoute {
            source: A,
            source_list: "planned".into(),
            destination: B,
            destination_list: "weekend".into(),
            mirror,
        }],
        rules: Rules::default(),
        progress_counting: ProgressCounting::Contiguous,
    }
}

#[test]
fn lists_are_bound_explicitly_and_only_confirmed_absence_can_remove() {
    let apply = |mirror, source: Option<bool>, destination| {
        let request = membership_request(mirror);
        policy::validate_request(&request).unwrap();
        let source = observed_item(
            source
                .map(|member| membership("planned", member))
                .into_iter()
                .collect(),
        );
        let target = observed_item(vec![
            membership("weekend", destination),
            membership("other", true),
        ]);
        plan(&request, &[(A, source), (B, target)], []).writes
    };
    assert!(apply(false, Some(false), true).is_empty());
    assert!(apply(true, None, true).is_empty());
    assert!(apply(true, Some(true), true).is_empty());
    let additions = apply(false, Some(true), false);
    assert_eq!(additions[0].fields, [membership("weekend", true)]);
    assert!(!additions[0].needs_review());
    let removals = apply(true, Some(false), true);
    assert_eq!(removals[0].fields, [membership("weekend", false)]);
    assert!(removals[0].needs_review());
    let proof = removals[0].contributors.first().unwrap();
    assert_eq!(proof.observation, Some(membership("planned", false)));
    assert_eq!(
        proof.destination_field.as_ref(),
        Some(&removals[0].fields[0].field)
    );
}

#[test]
fn a_mixed_write_guards_only_the_lists_it_can_change() {
    let weekend = membership("weekend", false);
    let other = membership("other", true);
    let note = FieldValue {
        field: Field::Note,
        value: Some(Value::Text("saved".into())),
        changed_at: None,
    };
    let item = observed_item(vec![weekend.clone(), other.clone(), note.clone()]);
    let fields = [membership("weekend", true), note.clone()];
    let lock = Lock {
        item_key: item.key.clone(),
        mode: LockMode::Permanent,
        value: other,
        baseline: None,
    };
    let locks = std::slice::from_ref(&lock);
    let effects = WriteEffects::new(None, [Selection::Membership, Selection::Notes], false);
    assert_eq!(effects.before(&item, &fields), [weekend, note]);
    assert!(!effects.blocked_by_lock(locks, &fields, false));
    assert!(!effects.blocked_by_lock(locks, &fields, true));
    assert!(effects.blocked_by_lock(locks, &[membership("other", false)], false));

    let profile = Profile {
        write_effects: [(
            Selection::Status,
            WriteEffect {
                affects: [Selection::Membership].into(),
                description: "Changes the planned list".into(),
            },
        )]
        .into(),
        ..Default::default()
    };
    let effects = WriteEffects::new(
        Some(&profile),
        [Selection::Membership, Selection::Notes],
        true,
    );
    assert!(effects.blocked_by_lock(locks, &fields, false));
    assert!(effects.before(&item, &fields).contains(&lock.value));
}

#[test]
fn list_only_creation_looks_up_confirmed_members_for_each_destination() {
    let mut request = membership_request(true);
    request.rules.create_entries = true;
    request.destinations.push(TRACKER);
    let library = Profile {
        lookup_namespaces: ["example.tracker".into()].into(),
        identity_namespaces: ["example.tracker".into()].into(),
        ..Default::default()
    };
    let profiles = [(B, library.clone()), (TRACKER, library)].into();
    let mut other = observed_item(vec![
        membership("planned", false),
        membership("other", true),
    ]);
    other.addresses = vec![ContentAddress::reference("example.tracker://media/43")];
    let source = observed_item(vec![membership("planned", true)]);
    let required = acquire::required(
        &request,
        &Graph::default(),
        &[(A, source), (A, other)],
        &profiles,
        &[],
    )
    .unwrap();
    assert_eq!(required, [(B, vec![ANIME.to_owned()])].into());
}

#[test]
fn membership_routes_guard_the_actual_list_and_detect_cycles() {
    let mut first = membership_request(false);
    first.rules.create_entries = false;
    let mut second = first.clone();
    let compatible = |second: &PreviewRequest| {
        validate_routes([(&first, true), (second, true)], Some, |_, _| &[]).is_ok()
    };
    assert!(!compatible(&second));
    second.memberships[0].destination_list = "other".into();
    assert!(compatible(&second));
    second.sources = vec![B];
    second.destinations = vec![A];
    let route = &mut second.memberships[0];
    route.source = B;
    route.destination = A;
    route.source_list = "weekend".into();
    route.destination_list = "planned".into();
    assert!(!compatible(&second));
    second.memberships[0].source_list = "other".into();
    assert!(compatible(&second));
    second.memberships.push(second.memberships[0].clone());
    assert!(policy::validate_request(&second).is_err());
}

#[test]
fn list_permissions_control_mirroring_and_unattended_writes() {
    let profile = |list: &str, removable, auto_consumed| Profile {
        maximum_writes: 1,
        capability_profiles: vec![CapabilityProfile {
            id: "entry".into(),
            fields: vec![FieldProfile {
                field: membership(list, true).field,
                writable: true,
                clearable: false,
                list: Some(ListProfile {
                    label: list.into(),
                    semantic: None,
                    removable,
                    auto_consumed,
                }),
                note_limit: None,
                scale: None,
            }],
            removable: false,
            creatable: false,
            append_history: false,
        }],
        ..Default::default()
    };
    let supported = |mirror, review, removable, auto_consumed| {
        let draft = PolicyDraft {
            name: "Weekend".into(),
            enabled: true,
            review,
            schedule: Schedule::Manual,
            request: membership_request(mirror),
        };
        let profiles = [
            (A, profile("planned", false, false)),
            (B, profile("weekend", removable, auto_consumed)),
        ]
        .into();
        routes::validate_support(&draft, &profiles).is_ok()
    };
    assert!(supported(false, false, false, false));
    assert!(!supported(true, true, false, false));
    assert!(supported(true, false, true, false));
    assert!(!supported(false, false, true, true));
    assert!(supported(false, true, true, true));
}
