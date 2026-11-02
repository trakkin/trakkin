use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use trakkin_mappings_language::parse;
use uuid::Uuid;

use super::fixtures::{A, B, evaluated, membership};
use crate::{
    models::catalog::{
        ContentAddress, Field, FieldValue, IdentifierPrecedence, Item, ItemValue as Value, Profile,
        State,
    },
    services::sync::{
        FindingKind, MembershipRoute, PreviewRequest, ProgressCounting, Rules,
        content::{self, Matching},
        plan, policy,
    },
    storage::mappings::ContentMappings,
};

const C: Uuid = Uuid::from_u128(4);
const SERIES: &str = "example.series://1";
const SHOW: &str = "example.show://2";
const ENTRY: &str = "example.tracker://media/1";
const LISTED: &str = "example.list://anime/5";

fn mappings(records: &[&str]) -> ContentMappings {
    ContentMappings {
        revision: String::new(),
        meanings: records
            .iter()
            .map(|text| evaluated(&parse(text).unwrap().records()[0]).into())
            .collect(),
        denials: Vec::new(),
        diagnostics: Vec::new(),
        unavailable: Default::default(),
    }
}

fn item(key: &str, own: &str, alternates: &[&str]) -> Item {
    Item {
        key: key.into(),
        addresses: vec![ContentAddress::reference(own)],
        alternates: alternates
            .iter()
            .copied()
            .map(ContentAddress::reference)
            .collect(),
        ..Item::default()
    }
}

fn counted(key: &str, own: &str, alternates: &[&str], progress: u32) -> Item {
    let counter = |reference| ContentAddress::counter(reference, "episode", "episode");
    let mut item = item(key, own, alternates);
    item.addresses.push(counter(own));
    item.alternates
        .extend(alternates.iter().copied().map(counter));
    item.state = Some(State {
        tracked: true,
        fields: vec![FieldValue {
            field: Field::Progress {
                axis: "episode".into(),
            },
            value: Some(Value::Count(progress)),
            changed_at: None,
        }],
        revision: None,
    });
    item
}

fn profile(namespace: &str, acquires: bool) -> Profile {
    let namespaces = BTreeSet::from([namespace.to_owned()]);
    Profile {
        lookup_namespaces: if acquires {
            namespaces.clone()
        } else {
            BTreeSet::new()
        },
        identity_namespaces: namespaces,
        ..Profile::default()
    }
}

fn tracker() -> BTreeMap<Uuid, Profile> {
    BTreeMap::from([
        (A, profile("local.media", false)),
        (B, profile("example.tracker", true)),
    ])
}

fn request(destinations: &[Uuid]) -> PreviewRequest {
    PreviewRequest {
        sources: vec![A],
        destinations: destinations.to_vec(),
        memberships: destinations
            .iter()
            .map(|&destination| MembershipRoute {
                source: A,
                source_list: "planned".into(),
                destination,
                destination_list: "weekend".into(),
                mirror: false,
            })
            .collect(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules::default(),
        selections: Vec::new(),
    }
}

fn anchored(
    request: &PreviewRequest,
    items: &mut [(Uuid, Item)],
    profiles: &BTreeMap<Uuid, Profile>,
    precedences: &BTreeMap<Uuid, IdentifierPrecedence>,
    records: &[&str],
) -> Vec<FindingKind> {
    let matching = Matching::new(request, profiles, precedences);
    for (_, item) in items.iter_mut() {
        item.anchors.clear();
        item.trusted.clear();
    }
    let (_, findings) = content::apply(mappings(records), items, &matching).unwrap();
    findings.summaries().map(|summary| summary.kind).collect()
}

fn progressed(
    source: Uuid,
    destination: Uuid,
    items: &mut [(Uuid, Item)],
    context: ContentMappings,
) -> (Vec<(String, u32)>, Vec<FindingKind>) {
    let request = PreviewRequest {
        sources: vec![source],
        destinations: vec![destination],
        memberships: Vec::new(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules::default(),
        selections: policy::selections(),
    };
    let profiles = BTreeMap::from([
        (A, profile("example.list", true)),
        (B, profile("example.tracker", true)),
        (C, profile("example.series", true)),
    ]);
    let precedences = BTreeMap::new();
    let matching = Matching::new(&request, &profiles, &precedences);
    let (meanings, findings) = content::apply(context, items, &matching).unwrap();
    let progress = plan(&request, items, meanings.iter().map(Arc::as_ref))
        .writes
        .into_iter()
        .flat_map(|write| {
            write
                .fields
                .into_iter()
                .filter_map(move |value| match (value.field, value.value) {
                    (Field::Progress { .. }, Some(Value::Count(count))) => {
                        Some((write.item_key.clone(), count))
                    }
                    _ => None,
                })
        })
        .collect();
    let findings = findings.summaries().map(|summary| summary.kind).collect();
    (progress, findings)
}

fn via(item: &Item) -> Vec<(Uuid, &str)> {
    item.anchors
        .iter()
        .map(|(library, anchor)| (*library, anchor.location()))
        .collect()
}

#[test]
fn the_most_native_connected_alternate_anchors_and_disagreements_are_reported() {
    let text = [
        "example.series://1 <=> example.tracker://media/1",
        "example.show://2 <=> example.tracker://media/2",
    ];
    let mut items = [
        (A, item("show", "local.media://item/1", &[SERIES, SHOW])),
        (B, item("first", ENTRY, &[])),
        (B, item("second", "example.tracker://media/2", &[])),
    ];
    let request = request(&[B]);
    let findings = anchored(&request, &mut items, &tracker(), &BTreeMap::new(), &text);
    assert_eq!(via(&items[0].1), [(B, SERIES)]);
    assert!(items[1].1.anchors.is_empty());
    assert_eq!(findings, [FindingKind::IdentifierConflict]);

    let preferred = BTreeMap::from([(
        A,
        IdentifierPrecedence {
            preferred: vec!["example.show".into()],
            ignored: Default::default(),
        },
    )]);
    anchored(&request, &mut items, &tracker(), &preferred, &text);
    assert_eq!(via(&items[0].1), [(B, SHOW)]);

    let ignored = BTreeMap::from([(
        A,
        IdentifierPrecedence {
            preferred: Vec::new(),
            ignored: ["example.series".into(), "example.show".into()].into(),
        },
    )]);
    assert!(anchored(&request, &mut items, &tracker(), &ignored, &text).is_empty());
    assert!(items[0].1.anchors.is_empty());
}

#[test]
fn alternates_anchor_toward_entries_the_destination_could_add() {
    let mut items = [(A, item("show", "local.media://item/1", &[SHOW, SERIES]))];
    anchored(
        &request(&[B]),
        &mut items,
        &tracker(),
        &BTreeMap::new(),
        &["example.series://1 <=> example.tracker://media/1"],
    );
    assert_eq!(via(&items[0].1), [(B, SERIES)]);
}

#[test]
fn shared_alternates_connect_without_mappings() {
    let mut items = [
        (A, item("show", "local.media://item/1", &[SHOW])),
        (B, item("entry", "example.tracker://media/9", &[SHOW])),
    ];
    anchored(
        &request(&[B]),
        &mut items,
        &tracker(),
        &BTreeMap::new(),
        &[],
    );
    assert_eq!(via(&items[0].1), [(B, SHOW)]);
    assert_eq!(via(&items[1].1), [(A, SHOW)]);
}

#[test]
fn owning_the_same_namespace_without_lookups_does_not_connect_items() {
    let profiles = BTreeMap::from([
        (A, profile("local.media", false)),
        (B, profile("local.media", false)),
    ]);
    let mut items = [
        (A, item("show", "local.media://server/1/item/1", &[SHOW])),
        (B, item("entry", "local.media://server/2/item/9", &[SHOW])),
    ];
    anchored(&request(&[B]), &mut items, &profiles, &BTreeMap::new(), &[]);
    assert_eq!(via(&items[0].1), [(B, SHOW)]);
    assert_eq!(via(&items[1].1), [(A, SHOW)]);
}

#[test]
fn each_destination_uses_its_own_first_connected_identifier() {
    let profiles = BTreeMap::from([
        (A, profile("example.list", true)),
        (B, profile("example.list", true)),
        (C, profile("example.tracker", true)),
    ]);
    let mut items = [(A, item("show", "example.list://anime/1", &[ENTRY]))];
    anchored(
        &request(&[B, C]),
        &mut items,
        &profiles,
        &BTreeMap::new(),
        &[],
    );
    assert_eq!(via(&items[0].1), [(C, ENTRY)]);

    let profiles = BTreeMap::from([
        (A, profile("local.media", false)),
        (B, profile("example.tracker", true)),
        (C, profile("example.list", true)),
    ]);
    let mut items = [(A, item("show", "local.media://item/1", &[ENTRY, LISTED]))];
    anchored(
        &request(&[B, C]),
        &mut items,
        &profiles,
        &BTreeMap::new(),
        &[],
    );
    assert_eq!(via(&items[0].1), [(B, ENTRY), (C, LISTED)]);
}

#[test]
fn an_identifier_that_reaches_another_entry_never_anchors_for_any_destination() {
    let profiles = BTreeMap::from([
        (A, profile("local.media", false)),
        (B, profile("example.tracker", true)),
        (C, profile("example.list", true)),
    ]);
    let mut items = [
        (A, item("show", "local.media://item/1", &[ENTRY, LISTED])),
        (B, item("first", ENTRY, &[])),
        (B, item("second", "example.tracker://media/2", &[])),
    ];
    let findings = anchored(
        &request(&[B, C]),
        &mut items,
        &profiles,
        &BTreeMap::new(),
        &["example.list://anime/5 <=> example.tracker://media/2"],
    );
    assert_eq!(via(&items[0].1), [(B, ENTRY)]);
    assert_eq!(findings, [FindingKind::IdentifierConflict]);
}

#[test]
fn quarantined_items_lose_their_anchors() {
    let mut items = [(A, item("show", "local.media://item/1", &[ENTRY]))];
    let request = request(&[B]);
    let (profiles, precedences) = (tracker(), BTreeMap::new());
    let matching = Matching::new(&request, &profiles, &precedences);
    let mut context = mappings(&[]);
    context.denials = vec![evaluated(
        &parse("# Different releases\nlocal.media://item/1 !<=> example.tracker://media/1")
            .unwrap()
            .records()[0],
    )];
    let (_, findings) = content::apply(context, &mut items, &matching).unwrap();
    assert!(items[0].1.anchors.is_empty());
    assert_eq!(
        findings
            .groups()
            .map(|(group, _)| group.kind)
            .collect::<Vec<_>>(),
        [FindingKind::MappingDiagnostic]
    );
}

#[test]
fn writes_name_the_identifier_used_for_their_destination() {
    let profiles = BTreeMap::from([
        (A, profile("local.media", false)),
        (B, profile("example.tracker", true)),
        (C, profile("example.list", true)),
    ]);
    let tracked = |item: Item, list, member| Item {
        state: Some(State {
            tracked: true,
            fields: vec![membership(list, member)],
            revision: None,
        }),
        ..item
    };
    let request = request(&[B, C]);
    let mut items = [
        (
            A,
            tracked(
                item("show", "local.media://item/1", &[ENTRY, LISTED]),
                "planned",
                true,
            ),
        ),
        (B, tracked(item("entry", ENTRY, &[]), "weekend", false)),
        (C, tracked(item("listed", LISTED, &[]), "weekend", false)),
    ];
    let precedences = BTreeMap::new();
    let matching = Matching::new(&request, &profiles, &precedences);
    let (meanings, _) = content::apply(mappings(&[]), &mut items, &matching).unwrap();
    let writes = plan(&request, &items, meanings.iter().map(Arc::as_ref)).writes;
    let matched = writes
        .iter()
        .flat_map(|write| {
            write
                .contributors
                .iter()
                .map(|contributor| (write.destination, contributor.matched_via.as_deref()))
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(
        matched,
        BTreeSet::from([(B, Some(ENTRY)), (C, Some(LISTED))])
    );
}

#[test]
fn trusted_counter_alternates_carry_progress_both_ways_and_through_rows() {
    let mut items = [
        (A, counted("listed", LISTED, &[ENTRY], 5)),
        (B, counted("entry", ENTRY, &[], 2)),
    ];
    let (progress, _) = progressed(A, B, &mut items, mappings(&[]));
    assert_eq!(progress, [("entry".to_owned(), 5)]);

    let mut items = [
        (A, counted("listed", LISTED, &[ENTRY], 2)),
        (B, counted("entry", ENTRY, &[], 5)),
    ];
    let (progress, _) = progressed(B, A, &mut items, mappings(&[]));
    assert_eq!(progress, [("listed".to_owned(), 5)]);

    let mut items = [
        (A, counted("listed", LISTED, &[ENTRY], 5)),
        (C, counted("series", SERIES, &[], 1)),
    ];
    let rows = mappings(&[
        "example.tracker://media/1 :: episode(episode=1..) <=> example.series://1 :: episode(episode=1..)",
    ]);
    let (progress, _) = progressed(A, C, &mut items, rows);
    assert_eq!(progress, [("series".to_owned(), 5)]);
}

#[test]
fn counter_alternates_apply_when_own_identifiers_already_match() {
    let mut items = [
        (A, counted("listed", LISTED, &[ENTRY], 5)),
        (B, counted("entry", ENTRY, &[], 2)),
    ];
    let rows = mappings(&["example.list://anime/5 <=> example.tracker://media/1"]);
    let (progress, _) = progressed(A, B, &mut items, rows);
    assert!(items[0].1.anchors.is_empty());
    assert_eq!(progress, [("entry".to_owned(), 5)]);
}

#[test]
fn rows_denials_and_conflicting_identifiers_override_counter_alternates() {
    let fresh = || {
        [
            (A, counted("listed", LISTED, &[ENTRY], 5)),
            (B, counted("entry", ENTRY, &[], 1)),
        ]
    };
    let rows = mappings(&[
        "example.list://anime/5 <=> example.tracker://media/1",
        "example.list://anime/5 :: episode(episode=2..) <=> example.tracker://media/1 :: episode(episode=1..)",
    ]);
    let (progress, findings) = progressed(A, B, &mut fresh(), rows);
    assert_eq!(progress, [("entry".to_owned(), 4)]);
    assert!(findings.is_empty());

    let mut denied = mappings(&[]);
    denied.denials = vec![evaluated(
        &parse("# Different numbering\nexample.list://anime/5 :: episode(episode=1..) !<=> example.tracker://media/1 :: episode(episode=1..)")
            .unwrap()
            .records()[0],
    )];
    let (progress, _) = progressed(A, B, &mut fresh(), denied);
    assert!(progress.is_empty());

    let mut items = [
        (A, counted("listed", LISTED, &[ENTRY], 5)),
        (B, counted("first", ENTRY, &[], 1)),
        (B, counted("second", "example.tracker://media/2", &[], 1)),
    ];
    let rows = mappings(&["example.list://anime/5 <=> example.tracker://media/2"]);
    let (progress, findings) = progressed(A, B, &mut items, rows);
    assert!(progress.is_empty());
    assert!(items[0].1.trusted.is_empty());
    assert!(findings.contains(&FindingKind::IdentifierConflict));
}
