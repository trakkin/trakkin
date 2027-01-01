use super::*;
use crate::library::{Artwork, FieldValue, ListProfile, Observation, State};

fn book(key: &str) -> Item {
    Item {
        capability_profile: "book".into(),
        key: key.into(),
        title: "Book".into(),
        ..Default::default()
    }
}

#[test]
fn namespace_capabilities_are_independent_of_identifier_schemas() {
    let mut caps = Profile {
        lookup_namespaces: vec!["local.archive".into(), "partner".into()],
        identity_namespaces: vec!["local.archive".into()],
        ..Default::default()
    };
    profile(&caps).unwrap();
    let mut entry = book("1");
    entry.addresses = vec![
        ContentAddress::reference("local.archive://Ω:004a/10.5"),
        ContentAddress::counter("local.archive://Ω:004a/10.5", "leaf", "position"),
    ];
    entry.alternates = vec![
        ContentAddress::reference("partner://opaque ID"),
        ContentAddress::selection("partner://series :: episode(episode=1)"),
    ];
    item(&entry).unwrap();
    entry.alternates.push(ContentAddress::reference("invalid"));
    assert!(item(&entry).is_err());
    caps.identity_namespaces.push("local.archive".into());
    assert!(profile(&caps).is_err());
    caps.identity_namespaces.clear();
    caps.lookup_namespaces.push("not a namespace".into());
    assert!(profile(&caps).is_err());
}

#[test]
fn counter_alternates_count_an_own_field_once_per_entry() {
    let mut entry = book("1");
    entry.addresses = vec![
        ContentAddress::reference("example://1"),
        ContentAddress::counter("example://1", "unit", "progress"),
    ];
    entry.alternates = vec![
        ContentAddress::reference("partner://1"),
        ContentAddress::scaled_counter("partner://1", "page", "progress", 10.try_into().unwrap()),
    ];
    item(&entry).unwrap();
    entry
        .alternates
        .push(ContentAddress::counter("partner://1", "leaf", "progress"));
    assert!(item(&entry).is_err());
    entry.alternates.pop();
    entry
        .alternates
        .push(ContentAddress::counter("partner://1", "page", "volume"));
    assert!(item(&entry).is_err());
}

#[test]
fn counters_require_one_positive_scale_per_field() {
    let mut entry = book("1");
    let address =
        ContentAddress::scaled_counter("example://1", "unit", "progress", 1000.try_into().unwrap());
    entry.addresses.push(address);
    item(&entry).unwrap();
    entry
        .addresses
        .push(ContentAddress::counter("example://1", "unit", "progress"));
    assert!(item(&entry).is_err());
    entry.addresses.pop();
    let Some(Location::Counter(counter)) = &mut entry.addresses[0].location else {
        panic!()
    };
    counter.ticks_per_unit = 0;
    assert!(item(&entry).is_err());
}

#[test]
fn game_observations_are_typed_but_cannot_be_written() {
    let field = field::Kind::NamedCount("games.example://stats/achievements".into());
    let mut entry = book("adventure");
    entry.state = Some(State {
        tracked: true,
        fields: vec![Observation::new(field.clone(), value::Kind::Count(8))],
        ..Default::default()
    });
    item(&entry).unwrap();
    entry.state.as_mut().unwrap().fields[0] =
        Observation::new(field.clone(), value::Kind::Flag(true));
    assert!(item(&entry).is_err());
    assert!(
        writes(&[Write {
            operation: Operation::Update as i32,
            item: entry.key,
            operation_id: "1".into(),
            fields: vec![FieldValue::new(field, value::Kind::Count(4))],
            ..Default::default()
        }])
        .is_err()
    );
}

#[test]
fn removal_requires_a_revision_and_cannot_be_combined_with_other_effects() {
    let mut write = Write {
        item: "book".into(),
        operation_id: vec![1],
        operation: Operation::Remove as i32,
        ..Default::default()
    };
    assert!(writes(std::slice::from_ref(&write)).is_err());
    write.expected_revision = Some("current".into());
    writes(std::slice::from_ref(&write)).unwrap();
    write.event = Some(Event::default());
    assert!(writes(std::slice::from_ref(&write)).is_err());
    write.event = None;
    write.fields.push(FieldValue::new(
        field::Kind::Completed(()),
        value::Kind::Flag(true),
    ));
    assert!(writes(std::slice::from_ref(&write)).is_err());
    write.operation = Operation::Update as i32;
    writes(&[write]).unwrap();
}

#[test]
fn a_membership_field_requires_its_list() {
    let mut caps = Profile {
        capability_profiles: vec![CapabilityProfile {
            id: "book".into(),
            fields: vec![FieldProfile::membership(
                "queue",
                ListProfile {
                    label: "Want to read".into(),
                    semantic: Some("planned".into()),
                    ..Default::default()
                },
                false,
            )],
            ..Default::default()
        }],
        ..Default::default()
    };
    profile(&caps).unwrap();
    caps.capability_profiles[0].fields[0].list = None;
    assert!(profile(&caps).is_err());
}

#[test]
fn values_are_typed_and_only_some_fields_can_be_cleared() {
    use field::Kind::{Membership, Note, Rating};
    use value::Kind::{Flag, Text};

    let queue = || Membership("queue".into());
    let value = |kind| Some(Value { kind });
    for (field, value, clears, valid) in [
        (queue(), value(Some(Flag(false))), false, true),
        (queue(), None, true, false),
        (Note(()), None, true, true),
        (Note(()), value(Some(Text("a\nb".into()))), false, true),
        (Note(()), value(Some(Text(String::new()))), false, false),
        (Note(()), value(Some(Text("a\0b".into()))), false, false),
        (Rating(()), None, true, true),
        (Rating(()), None, false, false),
        (Rating(()), value(None), true, false),
        (Rating(()), value(None), false, false),
    ] {
        let accepted = field_value(&Some(Field::new(field.clone())), &value, clears).is_ok();
        assert_eq!(accepted, valid, "{field:?} {value:?} {clears}");
    }
}

#[test]
fn capability_profile_ids_are_opaque_nonempty_and_unique() {
    let capabilities = CapabilityProfile {
        id: "provider/local:1".into(),
        ..Default::default()
    };
    let mut declared = Profile {
        capability_profiles: vec![capabilities.clone()],
        ..Default::default()
    };
    assert!(profile(&declared).is_ok());
    declared.capability_profiles.push(capabilities);
    assert!(profile(&declared).is_err());
    declared.capability_profiles = vec![CapabilityProfile::default()];
    assert!(profile(&declared).is_err());
    let mut entry = book("1");
    entry.capability_profile.clear();
    assert!(item(&entry).is_err());
}

#[test]
fn artwork_is_optional_and_has_no_empty_keys() {
    let mut entry = book("1");
    assert!(item(&entry).is_ok());
    entry.artwork = Some(Artwork {
        portrait: Some("cover".into()),
        ..Default::default()
    });
    assert!(item(&entry).is_ok());
    entry.artwork = Some(Artwork {
        portrait: Some("cover".into()),
        square: Some(String::new()),
        ..Default::default()
    });
    assert!(item(&entry).is_err());
}
