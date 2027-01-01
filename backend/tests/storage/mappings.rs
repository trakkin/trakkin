use std::{collections::BTreeSet, time::Duration};

use trakkin::{
    error::ApplicationErrorCode,
    models::{
        auth::ADMIN_ID,
        catalog::{Artwork, ContentAddress, Item, MetadataField, Profile},
        mappings::{
            CheckMapping, DecideMapping, ListMappingPositions, MappingOperator, QueryMappings,
            ResolveMappingUnits, SaveMappingRequest, SearchMappingEntries, TargetMapping,
        },
    },
    storage::{catalog::CatalogStore, mappings::MappingStore},
};
use trakkin_fixtures::git::assertion_id;
use trakkin_mappings_language::{Severity, StatementForm, parse, parse_record};
use trakkin_provider_sdk::common::ScalarValue;
use uuid::Uuid;

use crate::support::{
    catalog,
    database::TestDatabase,
    mappings::{self, Followed, claims, mapping_query, save},
};

#[tokio::test]
async fn an_invalid_entry_rejects_the_whole_submission() {
    let database = TestDatabase::create().await;
    let store = mappings::open(&database).await;
    let before = store.state().await.unwrap();
    let valid = "a://1 <=> b://1";
    for (document, line) in [
        ("a://1 :: part() => b://2 :: part(part=1..2)".into(), None),
        (format!("{valid}\n\nthis is not a mapping"), Some(3)),
        (format!("{valid}\na://2 @2 <=> b://2"), Some(2)),
        (format!("{valid}\n{valid}"), None),
    ] {
        let command = SaveMappingRequest {
            expected_fingerprint: before.fingerprint.clone(),
            record: document,
            replaces: None,
        };
        let error = store.save(command).await.unwrap_err();
        assert_eq!(error.code, ApplicationErrorCode::InvalidRequest);
        if let Some(line) = line {
            let line = format!("Line {line}");
            assert!(error.message.contains(&line), "{}", error.message);
        }
        assert_eq!(store.state().await.unwrap(), before);
    }
    let saved = save(&store, format!("# Reviewed\n{valid}\n\na://2 <=> b://2")).await;
    assert_eq!((saved.records, saved.active), (2, 2));
}

#[tokio::test]
async fn a_second_instance_reads_every_change_without_the_writer_lock() {
    let database = TestDatabase::create().await;
    let writer = mappings::open(&database).await;
    let original = "a://1 <=> b://1";
    let saved = save(&writer, original).await;
    let mut transaction = database.pool.begin().await.unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(0x7472616b6d617073_i64)
        .execute(&mut *transaction)
        .await
        .unwrap();
    let replica = database.path().join("replica");
    let reader = MappingStore::open(database.pool.clone(), &replica);
    let reader = tokio::time::timeout(Duration::from_secs(5), reader).await;
    let reader = reader.unwrap().unwrap();
    assert_eq!(reader.state().await.unwrap(), saved);
    assert_eq!(claims(&reader, ["a://1"]).await[0].len(), 1);
    transaction.rollback().await.unwrap();

    let noted = save(&writer, format!("# note Clearer explanation\n{original}")).await;
    assert_ne!(noted.fingerprint, saved.fingerprint);
    assert_eq!(noted.evaluation_revision, saved.evaluation_revision);
    let page = reader.query(mapping_query()).await.unwrap();
    assert_eq!(page.fingerprint, noted.fingerprint);
    assert!(page.items[0].canonical_record.contains("Clearer"));
    let corrected = writer
        .save(SaveMappingRequest {
            expected_fingerprint: noted.fingerprint,
            record: "a://1 <=> b://2".into(),
            replaces: Some(assertion_id(original)),
        })
        .await
        .unwrap();
    assert_ne!(corrected.evaluation_revision, saved.evaluation_revision);
    let deleted = writer
        .delete(TargetMapping {
            expected_fingerprint: corrected.fingerprint,
            mapping_id: assertion_id("a://1 <=> b://2"),
        })
        .await
        .unwrap();
    assert_eq!(deleted.records, 0);
    let page = reader.query(mapping_query()).await.unwrap();
    assert!(page.items.is_empty());
}

#[tokio::test]
async fn queries_search_literally_and_keep_their_cursor_to_themselves() {
    let database = TestDatabase::create().await;
    let store = mappings::open(&database).await;
    for record in [
        "# note CaseNeedle 100%_literal\na://one <=> b://one",
        "# note 1000xliteral\na://two => b://two",
        "# Different editions\na://three !<=> b://three",
    ] {
        save(&store, record).await;
    }
    let mapped = store
        .mapped(&["a://one".into(), "a://missing".into()])
        .await;
    assert_eq!(mapped.unwrap(), ["a://one".to_owned()].into());
    let query = || mapping_query();
    for (request, found, counts) in [
        (query(), 3, (3, 1)),
        (
            QueryMappings {
                operator: Some(MappingOperator::Equivalence),
                ..query()
            },
            2,
            (2, 1),
        ),
        (
            QueryMappings {
                operator: Some(MappingOperator::Implication),
                ..query()
            },
            1,
            (1, 0),
        ),
        (
            QueryMappings {
                search: Some("100%_literal".into()),
                ..query()
            },
            1,
            (1, 0),
        ),
        (
            QueryMappings {
                search: Some("caseneedle".into()),
                ..query()
            },
            1,
            (1, 0),
        ),
        (
            QueryMappings {
                endpoint: Some("a://three".into()),
                ..query()
            },
            1,
            (1, 1),
        ),
        (
            QueryMappings {
                catalog_only: true,
                ..query()
            },
            0,
            (0, 0),
        ),
    ] {
        let page = store.query(request.clone()).await.unwrap();
        assert_eq!(page.items.len(), found, "{request:?}");
        assert_eq!((page.records, page.rejected), counts, "{request:?}");
    }
    let mut request = QueryMappings {
        source: Some("local".into()),
        limit: 1,
        ..query()
    };
    let first = store.query(request.clone()).await.unwrap();
    assert_eq!(first.items.len(), 1);
    request.cursor = first.next_cursor;
    let second = store.query(request.clone()).await.unwrap();
    assert_eq!((second.records, second.rejected), (3, 1));
    assert_ne!(first.items[0].mapping_id, second.items[0].mapping_id);
    request.source = Some("other".into());
    assert!(store.query(request).await.is_err());
}

#[tokio::test]
async fn catalog_examples_prefer_direct_identifiers_and_follow_user_visibility() {
    let database = catalog::seeded_database().await;
    let pool = &database.pool;
    let store = mappings::open(&database).await;
    save(
        &store,
        "example.identities://title/tt0133093 <=> example.registry://movie/603",
    )
    .await;
    let reference = "example.registry://movie/603";
    let catalog = CatalogStore::new(pool.clone());
    let source = catalog.target(catalog::SOURCE).await.unwrap();
    let destination = catalog.target(catalog::DESTINATION).await.unwrap();
    let sequence = Item {
        key: "part".into(),
        title: "Sequence".into(),
        addresses: vec![ContentAddress::counter(reference, "part", "position")],
        ..Default::default()
    };
    catalog.record(&source, &sequence).await.unwrap();
    let mut movie = Item {
        key: "603".into(),
        title: "The Matrix".into(),
        addresses: vec![ContentAddress::reference(reference)],
        metadata: [(
            "genres".into(),
            MetadataField {
                label: "Genres".into(),
                values: vec![
                    ScalarValue::Text("Action".into()),
                    ScalarValue::Text("Sci-Fi".into()),
                ],
            },
        )]
        .into(),
        artwork: Artwork {
            portrait: Some("poster/1".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    catalog.record(&destination, &movie).await.unwrap();
    let filtered = QueryMappings {
        catalog_only: true,
        ..mapping_query()
    };
    let mut page = store.query(filtered.clone()).await.unwrap();
    assert_eq!((page.records, page.rejected), (1, 0));
    let result = page.items.remove(0);
    assert_eq!(result.catalog_items.len(), 1);
    let item = &result.catalog_items[0];
    assert!(item.direct);
    assert_eq!(item.reference, reference);
    assert_eq!(item.title, "The Matrix");
    let details = catalog
        .item(ADMIN_ID, item.library_id, &item.item_key)
        .await
        .unwrap();
    assert_eq!(details.metadata, movie.metadata);
    assert_eq!(item.artwork, movie.artwork);
    assert_eq!(
        item.connection_id,
        catalog::connection_id(catalog::DESTINATION)
    );
    movie.metadata.clear();
    catalog.record(&destination, &movie).await.unwrap();
    let updated = catalog
        .item(ADMIN_ID, item.library_id, &item.item_key)
        .await
        .unwrap();
    assert!(updated.metadata.is_empty());

    sqlx::query("UPDATE catalog_items SET tracked = FALSE WHERE library_id = $1")
        .bind(catalog::DESTINATION)
        .execute(pool)
        .await
        .unwrap();
    let sequence = store
        .query(filtered.clone())
        .await
        .unwrap()
        .items
        .remove(0)
        .catalog_items
        .remove(0);
    assert!(!sequence.direct);
    assert_eq!(sequence.item_key, "part");
    sqlx::query("UPDATE catalog_items SET removed_at = current_timestamp WHERE library_id = $1")
        .bind(catalog::SOURCE)
        .execute(pool)
        .await
        .unwrap();
    assert!(store.query(filtered).await.unwrap().items.is_empty());
    let hidden = store.query(mapping_query()).await.unwrap().items.remove(0);
    assert!(hidden.catalog_items.is_empty());
}

#[tokio::test]
async fn the_editor_finds_entries_and_positions_in_the_users_catalog() {
    const SHOW: &str = "example.registry://show/1";
    const BOOK: &str = "example.registry://book/1";

    let database = catalog::seeded_database().await;
    let store = mappings::open(&database).await;
    let catalog = CatalogStore::new(database.pool.clone());
    let source = catalog.target(catalog::DESTINATION).await.unwrap();
    let item = |key: &str, title: &str, address, alternates: &[&str]| Item {
        key: key.into(),
        title: title.into(),
        addresses: vec![address],
        alternates: alternates
            .iter()
            .copied()
            .map(ContentAddress::reference)
            .collect(),
        ..Default::default()
    };
    let mut show = item("show", "The Expanse", ContentAddress::reference(SHOW), &[]);
    show.addresses
        .push(ContentAddress::counter(SHOW, "episode", "episode"));
    show.artwork.portrait = Some("poster/1".into());
    let episode = |number: u32| {
        let selection = format!("{SHOW} :: episode(season=1, episode={number})");
        let mut episode = item(
            &format!("e{number}"),
            "Episode",
            ContentAddress::Selection { selection },
            &[],
        );
        episode.parent = Some("show".into());
        episode
    };
    let book = item(
        "book",
        "Leviathan Wakes",
        ContentAddress::reference(BOOK),
        &["example.other://book/9"],
    );
    for item in [&show, &episode(2), &episode(1), &book] {
        catalog.record(&source, item).await.unwrap();
    }

    let search_library = async |user_id, query: &str, library_id| {
        let command = SearchMappingEntries {
            user_id,
            query: query.into(),
            library_id,
        };
        store.search_entries(command).await.unwrap()
    };
    let search = async |query: &str| search_library(ADMIN_ID, query, None).await;
    for (query, found) in [("expanse", 1), (SHOW, 1), ("%", 0)] {
        assert_eq!(search(query).await.len(), found, "{query}");
    }
    for (user, library, found) in [
        (ADMIN_ID, catalog::DESTINATION, 1),
        (ADMIN_ID, catalog::SOURCE, 0),
        (Uuid::new_v4(), catalog::DESTINATION, 0),
    ] {
        let entries = search_library(user, "expanse", Some(library)).await;
        assert_eq!(entries.len(), found);
    }
    let entry = search("expanse").await.remove(0);
    assert_eq!(entry.reference, SHOW);
    assert_eq!(entry.title, show.title);
    assert_eq!(entry.artwork, show.artwork);
    assert_eq!(entry.parts[0].target, "episode");
    let entry = search("example.other://book/9").await.remove(0);
    assert_eq!(entry.reference, "example.other://book/9");
    let identifiers = entry.identifiers.iter().map(|id| id.reference.as_str());
    assert!(identifiers.eq([BOOK, "example.other://book/9"]));
    let profile = Profile {
        lookup_namespaces: ["example.registry".into()].into(),
        identity_namespaces: ["example.registry".into()].into(),
        ..Profile::default()
    };
    sqlx::query("UPDATE catalog_library_updates SET profile = $2 WHERE library_id = $1")
        .bind(catalog::DESTINATION)
        .bind(sqlx::types::Json(profile))
        .execute(&database.pool)
        .await
        .unwrap();
    assert_eq!(search("leviathan").await[0].reference, BOOK);

    let positions = store
        .positions(ListMappingPositions {
            user_id: ADMIN_ID,
            reference: SHOW.into(),
            target: "episode".into(),
            cursor: None,
        })
        .await
        .unwrap();
    let episodes = positions.rows.iter().map(|row| &row.coordinates["episode"]);
    assert!(episodes.eq(["1", "2"]));

    let check = async |text: &str, form: Option<&StatementForm>| {
        let command = CheckMapping {
            user_id: ADMIN_ID,
            text: text.into(),
            form: form.cloned(),
        };
        store.check(command).await.unwrap()
    };
    let statement = format!("{SHOW} <=> example.other://series/9");
    let record = parse_record(&statement, Default::default()).unwrap();
    let mut form = StatementForm::from(record.statement());
    let checked = check("", Some(&form)).await;
    assert!(checked.diagnostics.is_empty());
    assert_eq!(checked.record, Some(format!("{statement}\n")));
    assert!(checked.entries.keys().eq([SHOW]));
    form.right.selections[0].reference.clear();
    let unfinished = check("", Some(&form)).await;
    assert!(unfinished.record.is_none());
    assert!(unfinished.entries.contains_key(SHOW));

    // Another library's item can point at the same book.
    let other = catalog.target(catalog::SOURCE).await.unwrap();
    let edition = item(
        "edition",
        "Another edition",
        ContentAddress::reference("example.other://book/8"),
        &[BOOK],
    );
    catalog.record(&other, &edition).await.unwrap();
    let denial = format!("# Another edition\n{BOOK} !<=> example.other://book/8");
    save(&store, denial).await;
    for (reference, warning) in [
        ("example.other://book/8", Some(Severity::Warning)),
        ("example.other://book/9", None),
    ] {
        let checked = check(&format!("{BOOK} <=> {reference}"), None).await;
        assert!(checked.diagnostics.iter().map(|d| d.severity).eq(warning));
        assert_eq!(checked.entries[BOOK].title, "Leviathan Wakes");
    }
}

#[tokio::test]
async fn large_mappings_are_split_over_pages_without_skipping_one() {
    let database = TestDatabase::create().await;
    let store = mappings::open(&database).await;
    for ordinal in 0..6 {
        let note = "x".repeat(800_000);
        save(
            &store,
            format!("# note {note}\na://{ordinal} <=> b://{ordinal}"),
        )
        .await;
    }
    let mut request = mapping_query();
    let mut claims = BTreeSet::new();
    let mut pages = 0;
    loop {
        let page = store.query(request.clone()).await.unwrap();
        pages += 1;
        for item in page.items {
            assert!(claims.insert(item.mapping_id));
        }
        request.cursor = page.next_cursor;
        if request.cursor.is_none() {
            break;
        }
    }
    assert!(pages > 1);
    assert_eq!(claims.len(), 6);
}

#[tokio::test]
async fn an_export_holds_local_mappings_but_not_exclusions() {
    let database = TestDatabase::create().await;
    let followed = Followed::import(&database, "a://1 <=> b://1").await;
    let store = &followed.store;
    assert_eq!(store.export_local().await.unwrap(), "");
    let local = "# Same work\nc://1 <=> d://1\n\n# Different works\nc://2 !<=> d://2";
    let saved = save(store, local).await;
    let exclude = DecideMapping {
        expected_fingerprint: saved.fingerprint,
        mapping_id: assertion_id("a://1 <=> b://1"),
        rejected: true,
    };
    store.decide(exclude).await.unwrap();
    let exported = parse(&store.export_local().await.unwrap()).unwrap();
    let exported = exported.records().iter().map(|record| record.format());
    assert_eq!(
        exported.collect::<BTreeSet<_>>(),
        [
            "# Same work\nc://1 <=> d://1\n",
            "# Different works\nc://2 !<=> d://2\n"
        ]
        .map(String::from)
        .into()
    );
}

#[tokio::test]
async fn merging_and_splitting_components_agrees_with_a_fresh_lookup() {
    let database = TestDatabase::create().await;
    let store = mappings::open(&database).await;
    let command = || ResolveMappingUnits {
        expected_fingerprint: None,
        unit_keys: ["a://1", "b://2", "c://3", "d://4", "e://5"]
            .map(String::from)
            .into(),
    };
    let bridge = "b://2 <=> c://3";
    let unrelated = "e://5 <=> f://6";
    for (record, connected) in [
        (Some(unrelated), 0),
        (Some("a://1 <=> b://2"), 1),
        (Some("c://3 <=> d://4"), 1),
        (Some(bridge), 3),
        (None, 1),
    ] {
        if let Some(record) = record {
            save(&store, record).await;
        } else {
            let command = TargetMapping {
                expected_fingerprint: store.state().await.unwrap().fingerprint,
                mapping_id: assertion_id(bridge),
            };
            store.delete(command).await.unwrap();
        }
        let incremental = store.resolve_units(command()).await.unwrap();
        let fresh = mappings::open(&database).await;
        assert_eq!(incremental, fresh.resolve_units(command()).await.unwrap());
        assert_eq!(incremental.units[4].mapping_ids, [assertion_id(unrelated)]);
        let content = store.resolve_content(&["a://1".into()]).await.unwrap();
        assert_eq!(content.meanings.len(), connected);
    }
}

#[tokio::test]
async fn a_new_evaluator_evaluates_stored_mappings_again_when_the_store_opens() {
    let database = TestDatabase::create().await;
    let store = mappings::open(&database).await;
    save(&store, "a://1 <=> b://2").await;
    let expected = store.resolve_content(&["a://1".into()]).await.unwrap();
    sqlx::query("UPDATE mapping_evaluation SET evaluator = 0, revision = repeat('0', 64)")
        .execute(&database.pool)
        .await
        .unwrap();

    let store = mappings::open(&database).await;
    let resolved = store.resolve_content(&["a://1".into()]).await.unwrap();
    assert_eq!(resolved.revision, expected.revision);
    assert_eq!(resolved.meanings.len(), 1);
}

#[tokio::test]
async fn a_damaged_record_quarantines_only_its_component() {
    let database = TestDatabase::create().await;
    let store = mappings::open(&database).await;
    let records = "a://1 <=> b://1\n\na://1 <=> c://1\n\nd://1 <=> e://1";
    save(&store, records).await;
    let request = || ResolveMappingUnits {
        expected_fingerprint: None,
        unit_keys: vec!["a://1".into(), "d://1".into()],
    };
    let resolved = store.resolve_units(request()).await.unwrap();
    assert_eq!(resolved.units[0].mapping_ids.len(), 2);
    sqlx::query(
        r#"
UPDATE mapping_shards SET content = convert_to('not a mapping', 'UTF8')
WHERE source_id = 'local' AND path = $1
"#,
    )
    .bind(assertion_id("a://1 <=> c://1"))
    .execute(&database.pool)
    .await
    .unwrap();
    let resolved = store.resolve_units(request()).await.unwrap();
    assert!(resolved.units[0].mapping_ids.is_empty());
    assert_eq!(
        resolved.units[1].mapping_ids,
        [assertion_id("d://1 <=> e://1")]
    );
    assert_eq!(resolved.diagnostics.len(), 1);
    assert!(resolved.diagnostics[0].contains("a://1"));
}
