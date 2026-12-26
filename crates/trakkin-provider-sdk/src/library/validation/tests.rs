use super::*;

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
    let Some(content_address::Location::Counter(counter)) = &mut entry.addresses[0].location else {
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
fn membership_requires_a_list_and_an_explicit_boolean() {
    let key = field::Kind::Membership("queue".into());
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
    let field = Some(Field::new(key));
    assert!(field_value(&field, &None, true).is_err());
    field_value(
        &field,
        &Some(Value {
            kind: Some(value::Kind::Flag(false)),
        }),
        false,
    )
    .unwrap();
}

#[test]
fn notes_distinguish_text_from_clear() {
    let field = Some(Field::new(field::Kind::Note(())));
    field_value(&field, &None, true).unwrap();
    for (text, valid) in [("a\nb", true), ("", false), ("a\0b", false)] {
        let value = Some(Value {
            kind: Some(value::Kind::Text(text.into())),
        });
        assert_eq!(field_value(&field, &value, false).is_ok(), valid);
    }
}

#[test]
fn omissions_are_neither_empty_observations_nor_clear_commands() {
    let rating = field::Kind::Rating(());
    let key = Some(Field::new(rating));
    assert!(field_value(&key, &None, false).is_err());
    assert!(field_value(&key, &None, true).is_ok());
    let invalid = Some(Value { kind: None });
    assert!(field_value(&key, &invalid, true).is_err());
    assert!(field_value(&key, &invalid, false).is_err());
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

#[test]
fn reads_require_one_result_per_requested_key() {
    let keys = vec!["a".to_string(), "b".to_string()];
    let a = ItemResult::found(book("a"));
    let mut wrong = ItemResult::found(book("c"));
    wrong.key = "b".into();
    for items in [
        vec![a.clone()],
        vec![a.clone(), a.clone()],
        vec![a.clone(), ItemResult::absent("c".into())],
        vec![a.clone(), wrong],
    ] {
        assert!(item_results(&keys, &Items { items }).is_err());
    }
    assert!(
        item_results(
            &keys,
            &Items {
                items: vec![a, ItemResult::absent("b".into())]
            }
        )
        .is_ok()
    );
}
#[test]
fn ambiguous_writes_do_not_discard_other_confirmations() {
    let keys = vec!["a".into(), "b".into(), "c".into(), "d".into()];
    let mut wrong = WriteResult::applied(book("other"));
    wrong.item = "d".into();
    let mut response = Writes {
        results: vec![
            WriteResult::applied(book("b")),
            WriteResult::applied(book("a")),
            WriteResult::applied(book("b")),
            wrong,
            WriteResult::applied(book("extra")),
        ],
    };
    write_results(&keys, &mut response).unwrap();
    assert_eq!(response.results.len(), 4);
    assert_eq!(response.results[0], WriteResult::applied(book("a")));
    assert!(
        response.results[1..]
            .iter()
            .all(|r| matches!(r.outcome, Some(write_result::Outcome::Uncertain(_))))
    );
}
