use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::Duration,
};

use tempfile::tempdir;
use trakkin::{
    adapters::contract::{AdapterImageReference, AdapterKey},
    error::ApplicationErrorCode,
    models::{
        auth::OWNER_ID,
        catalog::{Artwork, ArtworkShape, ContentAddress, Item, MetadataField, Profile},
        mappings::{
            CheckMapping, DecideMapping, LOCAL_SOURCE, ListMappingPositions, MappingField,
            MappingFieldRole, MappingOperator, OrderMappingSources, QueryMappings,
            ResolveMappingUnits, SaveMapping, SaveMappingSource, SearchMappingEntries,
            SetMappingSourceEnabled, TargetMapping, TargetMappingSource,
        },
    },
    storage::{
        catalog::CatalogStore,
        images::{ImageAccessError, PostgresImageRepository},
        mappings::{MappingStore, MappingUpdates},
    },
};
use trakkin_fixtures::git::{GitServer, claim_id};
use trakkin_mappings_language::{Severity, StatementForm, parse_record};
use trakkin_provider_sdk::common::ScalarValue;
use uuid::Uuid;

use crate::support::{
    catalog,
    database::prepared_directory,
    mappings::{self, add_git_source, mapping_query, mapping_source},
};

const ORIGINAL: &str = "example.identities://title/tt0133093 <=> example.registry://movie/603";
const CORRECTION: &str = "example.identities://title/tt0133093 <=> example.registry://movie/604";

#[tokio::test]
async fn connections_and_remote_accounts_cannot_cross_user_boundaries() {
    let (_directory, database) = catalog::seeded_database().await;
    let pool = database.pool();
    let other: Uuid =
        sqlx::query_scalar("INSERT INTO app_users (name) VALUES ('Reader') RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap();
    let original = catalog::connection_id(catalog::SOURCE);
    let moved = sqlx::query("UPDATE connections SET user_id = $1 WHERE id = $2")
        .bind(other)
        .bind(original)
        .execute(&pool)
        .await
        .unwrap_err();
    assert_eq!(
        moved.as_database_error().unwrap().code().as_deref(),
        Some("23514")
    );

    let connection = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES ($1, $2, $3, 'Books', 'ready', now(), now())",
    )
    .bind(connection)
    .bind(other)
    .bind(catalog::PROVIDER)
    .execute(&pool)
    .await
    .unwrap();
    let duplicate = sqlx::query(
        "INSERT INTO accounts (
    id, connection_id, provider_key_namespace, provider_key_value,
    display_name, first_seen_at, last_seen_at
) VALUES ($1, $2, 'fixture', $3, 'Account', now(), now())",
    )
    .bind(Uuid::new_v4())
    .bind(connection)
    .bind(catalog::account_id(catalog::SOURCE).to_string())
    .execute(&pool)
    .await
    .unwrap_err();
    assert_eq!(
        duplicate.as_database_error().unwrap().constraint(),
        Some("account_owner")
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn images_belong_to_the_user_who_can_open_their_owner() {
    let (_directory, database) = catalog::seeded_database().await;
    let pool = database.pool();
    let images = PostgresImageRepository::new(pool.clone());
    let connection = catalog::connection_id(catalog::SOURCE);
    let other = Uuid::from_u128(99);
    for missing in [
        images.connection_icon(OWNER_ID, connection).await,
        images.source_icon(OWNER_ID, catalog::SOURCE).await,
    ] {
        assert!(matches!(missing, Err(ImageAccessError::NotFound)));
    }
    assert!(matches!(
        images.provider_icon(catalog::PROVIDER).await,
        Err(ImageAccessError::NotFound)
    ));
    for statement in [
        "UPDATE provider_installations
        SET metadata = '{\"icon\": \"data:image/png;base64,iVBORw0KGgo=\"}'",
        "UPDATE connections SET icon = 'avatar'",
        "UPDATE sources SET icon = 'composite'",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    let icon = images.provider_icon(catalog::PROVIDER).await.unwrap();
    assert_eq!(icon.content_type, "image/png");
    assert_eq!(icon.content, b"\x89PNG\r\n\x1a\n");

    let store = CatalogStore::new(pool.clone());
    let source = store.target(catalog::SOURCE).await.unwrap();
    let album = Item {
        key: "album".into(),
        title: "Album".into(),
        artwork: Artwork {
            square: Some("cover".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    store.record(&source, &album).await.unwrap();
    let artwork = |user, shape| images.item_artwork(user, catalog::SOURCE, "album", shape);
    let key = AdapterKey::new("fixture", catalog::SOURCE.to_string());
    for (target, expected) in [
        (
            images.connection_icon(OWNER_ID, connection).await,
            AdapterImageReference::ConnectionIcon("avatar".into()),
        ),
        (
            images.source_icon(OWNER_ID, catalog::SOURCE).await,
            AdapterImageReference::SourceIcon {
                source: key.clone(),
                key: "composite".into(),
            },
        ),
        (
            artwork(OWNER_ID, ArtworkShape::Square).await,
            AdapterImageReference::ItemArtwork {
                source: key,
                item: "album".into(),
                key: "cover".into(),
            },
        ),
    ] {
        let target = target.unwrap();
        assert_eq!(target.access.connection_id, connection);
        assert_eq!(target.image, expected);
    }
    for hidden in [
        artwork(OWNER_ID, ArtworkShape::Portrait).await,
        artwork(other, ArtworkShape::Square).await,
        images.connection_icon(other, connection).await,
        images.source_icon(other, catalog::SOURCE).await,
    ] {
        assert!(matches!(hidden, Err(ImageAccessError::NotFound)));
    }
}

#[tokio::test]
async fn invalid_entries_reject_the_entire_mapping_submission() {
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), &directory.path().join("mappings"))
        .await
        .unwrap();
    let before = store.state().await.unwrap();
    let submit = |record: String| SaveMapping {
        expected_fingerprint: before.fingerprint.clone(),
        record,
        replaces: None,
    };
    for (document, line) in [
        ("example.identities://series/1 :: part() => example.registry://series/2 :: part(part=1..2)".into(), None),
        (format!("{ORIGINAL}\n\nthis is not a mapping"), Some(3)),
        (format!("{ORIGINAL}\nexample.library://film/2 @2 <=> example.tracker://film/2"), Some(2)),
        (format!("{ORIGINAL}\n{ORIGINAL}"), None),
    ] {
        let error = store.save(submit(document)).await.unwrap_err();
        assert_eq!(error.code, ApplicationErrorCode::InvalidRequest);
        if let Some(line) = line {
            assert!(error.message.contains(&format!("Line {line}")), "{}", error.message);
        }
        assert_eq!(store.state().await.unwrap(), before);
    }

    let saved = store
        .save(submit(format!(
            "# Reviewed\n{ORIGINAL}\n\nexample.library://film/2 <=> example.tracker://film/2"
        )))
        .await
        .unwrap();
    assert_eq!(saved.records, 2);
    assert_eq!(saved.active, 2);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn source_metadata_edits_preserve_health_and_pending_checks() {
    let directory = prepared_directory().await;
    let remote_directory = tempdir().unwrap();
    let server = GitServer::open(remote_directory.path()).await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), &directory.path().join("mappings"))
        .await
        .unwrap();
    let source_id = add_git_source(&store, &server.remote).await;
    sqlx::query(
        "UPDATE mapping_sources SET
    last_error = 'Remote unavailable',
    consecutive_failures = 2,
    last_checked_at = NOW(),
    last_successful_check_at = NOW(),
    check_started_at = NOW()
WHERE id = $1
",
    )
    .bind(&source_id)
    .execute(&database.pool())
    .await
    .unwrap();
    let mut expected = mapping_source(&store, &source_id).await;
    let mut command = SaveMappingSource {
        expected_fingerprint: store.state().await.unwrap().fingerprint,
        id: Some(source_id.clone()),
        display_name: "Renamed community".into(),
        url: server.remote.clone(),
        branch: "main".into(),
        interval_minutes: Some(1),
        enabled: true,
    };
    store.save_source(command.clone()).await.unwrap();
    expected.display_name = command.display_name.clone();
    assert_eq!(mapping_source(&store, &source_id).await, expected);
    command.expected_fingerprint = store.state().await.unwrap().fingerprint;
    command.branch = "another-branch".into();
    store.save_source(command).await.unwrap();
    let changed = mapping_source(&store, &source_id).await;
    assert!(changed.last_error.is_none());
    assert!(changed.check_started_at.is_none());
    assert!(changed.last_successful_check_at.is_none());
    assert!(changed.last_checked_at.is_none());
    assert_eq!(changed.consecutive_failures, 0);
    assert_ne!(changed.next_check_at, expected.next_check_at);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn mapping_readers_catch_up_other_instances_without_taking_the_writer_lock() {
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let root = directory.path().join("mapping-repositories");
    let writer = MappingStore::open(database.pool(), &root).await.unwrap();
    let saved = writer
        .save(SaveMapping {
            expected_fingerprint: writer.state().await.unwrap().fingerprint,
            record: ORIGINAL.into(),
            replaces: None,
        })
        .await
        .unwrap();
    let mut transaction = database.pool().begin().await.unwrap();
    sqlx::query(
        "SELECT pg_advisory_xact_lock($1)
",
    )
    .bind(0x7472616b6d617073_i64)
    .execute(&mut *transaction)
    .await
    .unwrap();
    let replica = directory.path().join("replica");
    let reader = tokio::time::timeout(
        Duration::from_secs(5),
        MappingStore::open(database.pool(), &replica),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(reader.state().await.unwrap(), saved);
    let resolved = reader
        .resolve_units(ResolveMappingUnits {
            expected_fingerprint: Some(saved.fingerprint.clone()),
            unit_keys: vec!["example.identities://title/tt0133093".into()],
        })
        .await
        .unwrap();
    assert_eq!(resolved.units[0].claim_ids.len(), 1);
    assert_eq!(
        reader.sources().await.unwrap().fingerprint,
        saved.fingerprint
    );
    transaction.rollback().await.unwrap();
    let rejected = writer
        .save(SaveMapping {
            expected_fingerprint: saved.fingerprint,
            record: format!("# note Updated local addition\n{ORIGINAL}"),
            replaces: None,
        })
        .await
        .unwrap();
    assert_eq!(reader.state().await.unwrap(), rejected);
    let mut latest = rejected;
    for step in 0..8 {
        latest = writer
            .save(SaveMapping {
                expected_fingerprint: latest.fingerprint,
                record: format!("# note Updated local addition {step}\n{ORIGINAL}"),
                replaces: None,
            })
            .await
            .unwrap();
    }
    let page = reader.query(mapping_query()).await.unwrap();
    assert_eq!(page.fingerprint, latest.fingerprint);
    assert!(
        page.items[0]
            .canonical_record
            .contains("Updated local addition 7")
    );
    let deleted = writer
        .delete(TargetMapping {
            expected_fingerprint: latest.fingerprint,
            claim_id: claim_id(ORIGINAL),
        })
        .await
        .unwrap();
    assert_eq!(deleted.records, 0);
    assert!(
        reader
            .query(mapping_query())
            .await
            .unwrap()
            .items
            .is_empty()
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn mapping_checks_release_on_shutdown_and_recover_after_a_crash() {
    let directory = prepared_directory().await;
    let remote_directory = tempdir().unwrap();
    let server = GitServer::open(remote_directory.path()).await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    let source_id = add_git_source(&store, &server.remote).await;
    server.service.pause.send_replace(true);
    let (stop, shutdown) = tokio::sync::watch::channel(false);
    let worker = tokio::spawn(MappingUpdates::new(store.clone()).run(shutdown));
    server.wait_for_fetch().await;
    let in_flight = mapping_source(&store, &source_id).await;
    assert!(in_flight.check_started_at.is_some());

    stop.send_replace(true);
    tokio::time::timeout(Duration::from_secs(5), worker)
        .await
        .expect("shutdown releases the active check without waiting for Git")
        .unwrap();
    let cancelled = mapping_source(&store, &source_id).await;
    assert!(cancelled.check_started_at.is_none());
    assert_eq!(cancelled.last_checked_at, in_flight.last_checked_at);
    assert_eq!(cancelled.next_check_at, in_flight.next_check_at);
    server.service.pause.send_replace(false);

    sqlx::query(
        "UPDATE mapping_sources
SET check_started_at = NOW() - INTERVAL '16 minutes'
WHERE kind = 'git'
",
    )
    .execute(&database.pool())
    .await
    .unwrap();

    MappingUpdates::new(store.clone())
        .poll_due(time::OffsetDateTime::now_utc())
        .await
        .unwrap();
    let source = mapping_source(&store, &source_id).await;
    assert!(source.check_started_at.is_none());
    assert!(source.last_checked_at.is_some());
    assert!(source.next_check_at > source.last_checked_at);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn persistent_mapping_queries_keep_literal_search_and_cursor_scope() {
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), &directory.path().join("mappings"))
        .await
        .unwrap();
    for record in [
        "# note CaseNeedle 100%_literal\na://one <=> b://one",
        "# note 1000xliteral\na://two => b://two",
        "# Different editions\na://three !<=> b://three",
    ] {
        store
            .save(SaveMapping {
                expected_fingerprint: store.state().await.unwrap().fingerprint,
                record: record.into(),
                replaces: None,
            })
            .await
            .unwrap();
    }
    let mapped = store
        .mapped(&["a://one".into(), "a://missing".into()])
        .await
        .unwrap();
    assert_eq!(mapped, ["a://one".to_owned()].into());
    let all = store.query(mapping_query()).await.unwrap();
    assert_eq!((all.records, all.rejected), (3, 1));
    for (operator, counts) in [
        (MappingOperator::Equivalence, (2, 1)),
        (MappingOperator::Implication, (1, 0)),
    ] {
        let page = store
            .query(QueryMappings {
                operator: Some(operator),
                ..mapping_query()
            })
            .await
            .unwrap();
        assert_eq!((page.records, page.rejected), counts);
    }
    let mut request = mapping_query();
    request.source = Some("local".into());
    request.limit = 1;
    let first = store.query(request.clone()).await.unwrap();
    assert_eq!(first.items.len(), 1);
    assert_eq!((first.records, first.rejected), (3, 1));
    request.cursor = first.next_cursor;
    let second = store.query(request.clone()).await.unwrap();
    assert_eq!((second.records, second.rejected), (3, 1));
    assert_ne!(first.items[0].claim_id, second.items[0].claim_id);
    request.source = Some("other".into());
    assert!(store.query(request).await.is_err());
    let mut request = mapping_query();
    request.search = Some("100%_literal".into());
    let page = store.query(request).await.unwrap();
    assert_eq!(page.items.len(), 1);
    let mut request = mapping_query();
    request.search = Some("caseneedle".into());
    assert_eq!(store.query(request).await.unwrap().items.len(), 1);
    let mut request = mapping_query();
    request.endpoint = Some("a://three".into());
    let page = store.query(request).await.unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!((page.records, page.rejected), (1, 1));
    let form = &page.items[0].form;
    assert_eq!(form.left.selections[0].reference, "a://three");
    assert_eq!(form.right.selections[0].reference, "b://three");
    assert!(page.items[0].catalog_items.is_empty());
    let mut request = mapping_query();
    request.catalog_only = true;
    let empty = store.query(request).await.unwrap();
    assert!(empty.items.is_empty());
    assert_eq!((empty.records, empty.rejected), (0, 0));
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn catalog_examples_prefer_direct_identifiers_and_follow_user_visibility() {
    let (directory, database) = catalog::seeded_database().await;
    let pool = database.pool();
    let store = MappingStore::open(pool.clone(), &directory.path().join("mappings"))
        .await
        .unwrap();
    store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: ORIGINAL.into(),
            replaces: None,
        })
        .await
        .unwrap();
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
        .item(OWNER_ID, item.source_id, &item.item_key)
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
        .item(OWNER_ID, item.source_id, &item.item_key)
        .await
        .unwrap();
    assert!(updated.metadata.is_empty());

    sqlx::query("UPDATE catalog_items SET tracked = FALSE WHERE source_id = $1")
        .bind(catalog::DESTINATION)
        .execute(&pool)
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
    sqlx::query("UPDATE catalog_items SET removed_at = CURRENT_TIMESTAMP WHERE source_id = $1")
        .bind(catalog::SOURCE)
        .execute(&pool)
        .await
        .unwrap();
    assert!(store.query(filtered).await.unwrap().items.is_empty());
    let hidden = store.query(mapping_query()).await.unwrap().items.remove(0);
    assert!(hidden.catalog_items.is_empty());
}

#[tokio::test]
async fn mapping_editor_reads_entries_and_positions_from_the_users_catalog() {
    let (directory, database) = catalog::seeded_database().await;
    let pool = database.pool();
    let store = MappingStore::open(pool.clone(), &directory.path().join("mappings"))
        .await
        .unwrap();
    let reference = "example.registry://show/1";
    let catalog = CatalogStore::new(pool.clone());
    let source = catalog.target(catalog::DESTINATION).await.unwrap();
    let show = Item {
        key: "show".into(),
        title: "The Expanse".into(),
        addresses: vec![
            ContentAddress::reference(reference),
            ContentAddress::counter(reference, "episode", "episode"),
        ],
        artwork: Artwork {
            portrait: Some("poster/1".into()),
            landscape: Some("backdrop/1".into()),
            square: None,
        },
        ..Default::default()
    };
    catalog.record(&source, &show).await.unwrap();
    for (key, episode) in [("e2", 2), ("e1", 1)] {
        let item = Item {
            key: key.into(),
            parent: Some("show".into()),
            title: format!("Episode {episode}"),
            addresses: vec![ContentAddress::Selection {
                selection: format!("{reference} :: episode(season=1, episode={episode})"),
            }],
            ..Default::default()
        };
        catalog.record(&source, &item).await.unwrap();
    }

    let search_library = |user_id, query: &str, source_id| {
        store.search_entries(SearchMappingEntries {
            user_id,
            query: query.into(),
            source_id,
        })
    };
    let search = |user_id, query: &str| search_library(user_id, query, None);
    let entries = search(OWNER_ID, "expanse").await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].reference, reference);
    assert_eq!(entries[0].title, "The Expanse");
    assert_eq!(entries[0].artwork, show.artwork);
    assert_eq!(entries[0].parts[0].target, "episode");
    assert_eq!(
        entries[0].parts[0].fields,
        [
            MappingField {
                name: "season".into(),
                role: MappingFieldRole::Segment,
            },
            MappingField {
                name: "episode".into(),
                role: MappingFieldRole::Ordinal,
            },
        ]
    );
    assert_eq!(search(OWNER_ID, reference).await.unwrap().len(), 1);
    for (library, found) in [(catalog::DESTINATION, 1), (catalog::SOURCE, 0)] {
        let entries = search_library(OWNER_ID, "expanse", Some(library))
            .await
            .unwrap();
        assert_eq!(entries.len(), found);
    }
    let book = Item {
        key: "book".into(),
        title: "Leviathan Wakes".into(),
        addresses: vec![ContentAddress::reference("example.registry://book/1")],
        alternates: vec![ContentAddress::reference("example.other://book/9")],
        ..Default::default()
    };
    catalog.record(&source, &book).await.unwrap();
    let entries = search(OWNER_ID, "example.other://book/9").await.unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].reference, "example.other://book/9");
    assert_eq!(
        entries[0]
            .identifiers
            .iter()
            .map(|identifier| identifier.reference.as_str())
            .collect::<Vec<_>>(),
        ["example.registry://book/1", "example.other://book/9"]
    );
    let profile = Profile {
        lookup_namespaces: ["example.registry".into()].into(),
        identity_namespaces: ["example.registry".into()].into(),
        ..Profile::default()
    };
    sqlx::query("UPDATE catalog_source_updates SET profile = $2 WHERE source_id = $1")
        .bind(catalog::DESTINATION)
        .bind(sqlx::types::Json(profile))
        .execute(&pool)
        .await
        .unwrap();
    let entries = search(OWNER_ID, "leviathan").await.unwrap();
    assert_eq!(entries[0].reference, "example.registry://book/1");
    assert!(search(Uuid::new_v4(), "expanse").await.unwrap().is_empty());
    assert!(search(OWNER_ID, "%").await.unwrap().is_empty());

    let positions = store
        .positions(ListMappingPositions {
            user_id: OWNER_ID,
            reference: reference.into(),
            target: "episode".into(),
            cursor: None,
        })
        .await
        .unwrap();
    assert_eq!(
        positions
            .rows
            .iter()
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        ["season 1 \u{00b7} episode 1", "season 1 \u{00b7} episode 2"]
    );
    assert!(positions.next.is_none());

    let record = parse_record(
        &format!("{reference} <=> example.other://series/9"),
        Default::default(),
    )
    .unwrap();
    let checked = store
        .check(CheckMapping {
            user_id: OWNER_ID,
            text: String::new(),
            form: Some(StatementForm::from(record.statement())),
        })
        .await
        .unwrap();
    assert!(checked.diagnostics.is_empty());
    assert_eq!(
        checked.record.as_deref(),
        Some("example.registry://show/1 <=> example.other://series/9\n")
    );
    assert_eq!(
        checked.entries.keys().collect::<Vec<_>>(),
        [&reference.to_owned()]
    );
    let mut unfinished = StatementForm::from(record.statement());
    unfinished.right.selections[0].reference.clear();
    let checked = store
        .check(CheckMapping {
            user_id: OWNER_ID,
            text: String::new(),
            form: Some(unfinished),
        })
        .await
        .unwrap();
    assert!(checked.record.is_none());
    assert!(checked.entries.contains_key(reference));

    // Another library's item can point at the same book.
    let edition = Item {
        key: "edition".into(),
        title: "Another edition".into(),
        addresses: vec![ContentAddress::reference("example.other://book/8")],
        alternates: vec![ContentAddress::reference("example.registry://book/1")],
        ..Default::default()
    };
    let other = catalog.target(catalog::SOURCE).await.unwrap();
    catalog.record(&other, &edition).await.unwrap();
    store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: "# Another edition\nexample.registry://book/1 !<=> example.other://book/8"
                .into(),
            replaces: None,
        })
        .await
        .unwrap();
    for (text, warning) in [
        (
            "example.registry://book/1 <=> example.other://book/8",
            Some(Severity::Warning),
        ),
        ("example.registry://book/1 <=> example.other://book/9", None),
    ] {
        let checked = store
            .check(CheckMapping {
                user_id: OWNER_ID,
                text: text.into(),
                form: None,
            })
            .await
            .unwrap();
        assert!(checked.diagnostics.iter().map(|d| d.severity).eq(warning));
        assert_eq!(
            checked.entries["example.registry://book/1"].title,
            "Leviathan Wakes"
        );
    }
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn reopening_preserves_committed_mappings_and_search_results() {
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let root = directory.path().join("mappings");
    let store = MappingStore::open(database.pool(), &root).await.unwrap();
    let before = store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: ORIGINAL.into(),
            replaces: None,
        })
        .await
        .unwrap();
    let mut request = mapping_query();
    request.endpoint = Some("example.identities://title/tt0133093".into());
    let page = store.query(request.clone()).await.unwrap();
    assert_eq!(page.items[0].claim_id, claim_id(ORIGINAL));
    drop(store);
    let store = MappingStore::open(database.pool(), &root).await.unwrap();
    assert_eq!(store.state().await.unwrap(), before);
    assert_eq!(mapping_source(&store, LOCAL_SOURCE).await.cached_records, 1);
    assert_eq!(store.query(request).await.unwrap(), page);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn mapping_pages_bound_large_documents_without_skipping_records() {
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), &directory.path().join("mappings"))
        .await
        .unwrap();
    for ordinal in 0..6 {
        store
            .save(SaveMapping {
                expected_fingerprint: store.state().await.unwrap().fingerprint,
                record: format!(
                    "# note {}\na://large/{ordinal} <=> b://large/{ordinal}",
                    "x".repeat(800_000)
                ),
                replaces: None,
            })
            .await
            .unwrap();
    }
    let mut request = mapping_query();
    let first = store.query(request.clone()).await.unwrap();
    assert!(!first.items.is_empty());
    assert!(
        first.items.len() < 6,
        "the count limit alone must not admit an unbounded page"
    );
    let mut ids = first
        .items
        .iter()
        .map(|item| item.claim_id.clone())
        .collect::<BTreeSet<_>>();
    request.cursor = first.next_cursor;
    assert!(request.cursor.is_some());
    loop {
        let page = store.query(request.clone()).await.unwrap();
        for item in page.items {
            assert!(ids.insert(item.claim_id));
        }
        if page.next_cursor.is_none() {
            break;
        }
        request.cursor = page.next_cursor;
    }
    assert_eq!(ids.len(), 6);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn authored_notes_change_browse_revision_without_invalidating_mapping_meaning() {
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let root = directory.path().join("mappings");
    let store = MappingStore::open(database.pool(), &root).await.unwrap();
    let first = store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: format!("# note First explanation\n{ORIGINAL}"),
            replaces: None,
        })
        .await
        .unwrap();
    let second = store
        .save(SaveMapping {
            expected_fingerprint: first.fingerprint.clone(),
            record: format!("# note Clearer explanation\n{ORIGINAL}"),
            replaces: Some(claim_id(ORIGINAL)),
        })
        .await
        .unwrap();
    assert_ne!(first.fingerprint, second.fingerprint);
    assert_eq!(first.evaluation_revision, second.evaluation_revision);
    let changed = store
        .save(SaveMapping {
            expected_fingerprint: second.fingerprint.clone(),
            record: CORRECTION.into(),
            replaces: Some(claim_id(ORIGINAL)),
        })
        .await
        .unwrap();
    assert_ne!(second.evaluation_revision, changed.evaluation_revision);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn reviewed_corpus_import_retains_last_good_commit_and_local_exclusions() {
    let directory = prepared_directory().await;
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    let revision = server.commit(ORIGINAL).await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    let source = add_git_source(&store, &server.remote).await;
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    let worker = MappingUpdates::new(store.clone());
    worker.poll_due(now).await.unwrap();
    assert_eq!(
        mapping_source(&store, &source).await.revision.as_deref(),
        Some(revision.as_str())
    );
    let expected = store.state().await.unwrap();
    assert_eq!(expected.records, 1);
    let id = claim_id(ORIGINAL);
    let blocked = store
        .decide(DecideMapping {
            expected_fingerprint: expected.fingerprint,
            claim_id: id.clone(),
            rejected: true,
        })
        .await
        .unwrap();
    assert_eq!((blocked.active, blocked.rejected), (0, 1));
    assert!(
        store
            .resolve_units(ResolveMappingUnits {
                expected_fingerprint: None,
                unit_keys: vec!["example.identities://title/tt0133093".into()]
            })
            .await
            .unwrap()
            .units[0]
            .claim_ids
            .is_empty()
    );

    server
        .commit_files(BTreeMap::from([(
            "manifest.toml".into(),
            "not a corpus".into(),
        )]))
        .await;
    worker
        .poll_due(now + time::Duration::seconds(61))
        .await
        .unwrap();
    let failed = mapping_source(&store, &source).await;
    assert_eq!(failed.revision.as_deref(), Some(revision.as_str()));
    assert_eq!(failed.consecutive_failures, 1);
    assert_eq!(store.state().await.unwrap(), blocked);

    let updated = server
        .commit(&format!("{ORIGINAL}\n\narchive.private://collection/17 :: entry(order=published, entry=4..6) => tracker.private://work/9 :: step(step=1..3)"))
        .await;
    worker
        .poll_due(now + time::Duration::seconds(250))
        .await
        .unwrap();
    let refreshed = mapping_source(&store, &source).await;
    assert_eq!(refreshed.revision.as_deref(), Some(updated.as_str()));
    assert_eq!(refreshed.consecutive_failures, 0);
    let units = store
        .resolve_units(ResolveMappingUnits {
            expected_fingerprint: None,
            unit_keys: vec!["archive.private://collection/17".into()],
        })
        .await
        .unwrap();
    assert_eq!(units.units[0].claim_ids.len(), 1);
    let after = store
        .revert(TargetMapping {
            expected_fingerprint: units.fingerprint,
            claim_id: id,
        })
        .await
        .unwrap();
    assert_eq!((after.active, after.rejected), (2, 0));
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn lost_cache_can_fast_forward_but_rewritten_history_requires_an_explicit_reset() {
    let directory = prepared_directory().await;
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    let original = server.commit(ORIGINAL).await;
    let db = mappings::isolated_database(directory.path()).await;
    let cache = directory.path().join("mappings");
    let store = Arc::new(MappingStore::open(db.pool(), &cache).await.unwrap());
    let source = add_git_source(&store, &server.remote).await;
    let worker = MappingUpdates::new(store.clone());
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(2);
    worker.poll_due(now).await.unwrap();
    let initial = store.state().await.unwrap();
    let installed = mapping_source(&store, &source).await;
    assert_eq!(installed.revision.as_deref(), Some(original.as_str()));
    worker
        .poll_due(now + time::Duration::seconds(70))
        .await
        .unwrap();
    assert_eq!(store.state().await.unwrap(), initial);
    tokio::fs::remove_dir_all(cache.join(&source))
        .await
        .unwrap();
    let forward = server.commit(CORRECTION).await;
    worker
        .poll_due(now + time::Duration::seconds(140))
        .await
        .unwrap();
    assert_eq!(
        mapping_source(&store, &source).await.revision.as_deref(),
        Some(forward.as_str())
    );
    let accepted = store.query(mapping_query()).await.unwrap();
    assert_eq!(accepted.items[0].claim_id, claim_id(CORRECTION));
    let rewind = tokio::process::Command::new("git")
        .arg("--git-dir")
        .arg(&server.source)
        .args(["update-ref", "refs/heads/main", &original, &forward])
        .status()
        .await
        .unwrap();
    assert!(rewind.success());
    for (elapsed, clear) in [(210, false), (600, true)] {
        if clear {
            tokio::fs::remove_dir_all(cache.join(&source))
                .await
                .unwrap();
        }
        worker
            .poll_due(now + time::Duration::seconds(elapsed))
            .await
            .unwrap();
        let rejected = mapping_source(&store, &source).await;
        assert_eq!(rejected.revision.as_deref(), Some(forward.as_str()));
        assert!(
            rejected
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("remove and re-add")),
            "{:?}",
            rejected.last_error
        );
        assert_eq!(store.query(mapping_query()).await.unwrap(), accepted);
    }
    store
        .delete_source(TargetMappingSource {
            expected_fingerprint: store.sources().await.unwrap().fingerprint,
            id: source,
        })
        .await
        .unwrap();
    let source = add_git_source(&store, &server.remote).await;
    worker
        .poll_due(now + time::Duration::seconds(900))
        .await
        .unwrap();
    assert_eq!(
        mapping_source(&store, &source).await.revision.as_deref(),
        Some(original.as_str())
    );
    let reset = store.state().await.unwrap();
    assert_eq!(reset.records, initial.records);
    let units = store
        .resolve_units(ResolveMappingUnits {
            expected_fingerprint: None,
            unit_keys: vec![
                "example.registry://movie/603".into(),
                "example.registry://movie/604".into(),
            ],
        })
        .await
        .unwrap();
    assert_eq!(units.units[0].claim_ids.len(), 1);
    assert!(units.units[1].claim_ids.is_empty());
    db.shutdown().await.unwrap();
}

#[tokio::test]
async fn overlapping_sources_follow_priority_and_keep_local_exclusions() {
    let directory = prepared_directory().await;
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    server
        .commit("# Remote\na://1 <=> b://1\n\na://2 <=> b://2")
        .await;
    let database = mappings::isolated_database(directory.path()).await;
    let root = directory.path().join("mappings");
    let store = Arc::new(MappingStore::open(database.pool(), &root).await.unwrap());
    let source = add_git_source(&store, &server.remote).await;
    MappingUpdates::new(store.clone())
        .poll_due(time::OffsetDateTime::now_utc() + time::Duration::seconds(1))
        .await
        .unwrap();
    let local = store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: "# Local\na://1 <=> b://1".into(),
            replaces: None,
        })
        .await
        .unwrap();
    assert_eq!(local.records, 2);
    let lookup = || QueryMappings {
        endpoint: Some("a://1".into()),
        ..mapping_query()
    };
    assert_eq!(
        store.query(lookup()).await.unwrap().items[0].metadata,
        [" Local"]
    );
    let reordered = store
        .order_sources(OrderMappingSources {
            expected_fingerprint: local.fingerprint,
            source_ids: vec![source.clone(), LOCAL_SOURCE.into()],
        })
        .await
        .unwrap();
    let row = store.query(lookup()).await.unwrap().items.remove(0);
    assert_eq!(row.selected_source, source);
    assert_eq!(row.metadata, [" Remote"]);
    let blocked = store
        .decide(DecideMapping {
            expected_fingerprint: reordered.fingerprint,
            claim_id: row.claim_id.clone(),
            rejected: true,
        })
        .await
        .unwrap();
    assert_eq!((blocked.records, blocked.rejected), (2, 1));
    let disabled = store
        .set_source_enabled(SetMappingSourceEnabled {
            expected_fingerprint: blocked.fingerprint,
            id: source,
            enabled: false,
        })
        .await
        .unwrap();
    assert_eq!((disabled.records, disabled.rejected), (1, 1));
    let restored = store
        .revert(TargetMapping {
            expected_fingerprint: disabled.fingerprint,
            claim_id: row.claim_id,
        })
        .await
        .unwrap();
    assert_eq!((restored.records, restored.rejected), (1, 0));
    assert_eq!(
        store.query(lookup()).await.unwrap().items[0].metadata,
        [" Local"]
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn approved_denials_use_source_precedence_in_both_directions() {
    let directory = prepared_directory().await;
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    server.commit("a://1 <=> b://1").await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    let source = add_git_source(&store, &server.remote).await;
    MappingUpdates::new(store.clone())
        .poll_due(time::OffsetDateTime::now_utc() + time::Duration::seconds(1))
        .await
        .unwrap();
    let before = store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: "# Different works\nb://1 !<=> a://1".into(),
            replaces: None,
        })
        .await
        .unwrap();
    assert_eq!((before.active, before.rejected), (1, 1));
    let request = || ResolveMappingUnits {
        expected_fingerprint: None,
        unit_keys: vec!["a://1".into(), "b://1".into()],
    };
    assert!(
        store
            .resolve_units(request())
            .await
            .unwrap()
            .units
            .iter()
            .all(|unit| unit.claim_ids.is_empty())
    );
    let after = store
        .order_sources(OrderMappingSources {
            expected_fingerprint: before.fingerprint,
            source_ids: vec![source.clone(), "local".into()],
        })
        .await
        .unwrap();
    assert!(
        store
            .resolve_units(request())
            .await
            .unwrap()
            .units
            .iter()
            .all(|unit| unit.claim_ids.len() == 1)
    );
    let removed = store
        .delete_source(TargetMappingSource {
            expected_fingerprint: after.fingerprint,
            id: source,
        })
        .await
        .unwrap();
    assert_eq!(removed.records, 1);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn imports_after_a_restart_match_a_fresh_catalog_with_local_overrides() {
    let directory = prepared_directory().await;
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    server
        .commit("a://1 <=> b://1\n\na://2 <=> b://2\n\n# Kept note\na://4 <=> b://4")
        .await;
    let database = mappings::isolated_database(directory.path()).await;
    let root = directory.path().join("mappings");
    let store = Arc::new(MappingStore::open(database.pool(), &root).await.unwrap());
    let source = add_git_source(&store, &server.remote).await;
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    MappingUpdates::new(store.clone())
        .poll_due(now)
        .await
        .unwrap();
    let by_source = QueryMappings {
        source: Some(source.clone()),
        ..mapping_query()
    };
    let before = store.query(by_source.clone()).await.unwrap();
    assert_eq!(before.items.len(), 3);
    assert!(
        before
            .items
            .iter()
            .any(|row| row.canonical_record.contains("Kept note"))
    );

    async fn overlay(store: &MappingStore) {
        let blocked = store
            .decide(DecideMapping {
                expected_fingerprint: store.state().await.unwrap().fingerprint,
                claim_id: claim_id("a://1 <=> b://1"),
                rejected: true,
            })
            .await
            .unwrap();
        store
            .save(SaveMapping {
                expected_fingerprint: blocked.fingerprint,
                record: "a://1 <=> b://5".into(),
                replaces: None,
            })
            .await
            .unwrap();
    }
    overlay(&store).await;
    let installed = store.query(mapping_query()).await.unwrap();
    drop(store);

    let updated = server
        .commit("a://1 <=> b://1\n\na://3 <=> b://3\n\n# Changed note\na://4 <=> b://4")
        .await;
    let restarted = Arc::new(MappingStore::open(database.pool(), &root).await.unwrap());
    assert_eq!(restarted.query(mapping_query()).await.unwrap(), installed);
    MappingUpdates::new(restarted.clone())
        .poll_due(now + time::Duration::seconds(61))
        .await
        .unwrap();
    let after = restarted.query(by_source).await.unwrap();
    let kept = claim_id("a://1 <=> b://1");
    assert_eq!(after.items.len(), 3);
    assert!(
        after
            .items
            .iter()
            .any(|row| row.claim_id == kept && row.rejected)
    );
    assert!(
        after
            .items
            .iter()
            .any(|row| row.canonical_statement == "a://3 <=> b://3")
    );
    assert!(
        after
            .items
            .iter()
            .any(|row| row.canonical_statement == "a://4 <=> b://4"
                && row.canonical_record.contains("Changed note"))
    );
    let installed = mapping_source(&restarted, &source).await;
    assert_eq!(installed.revision, Some(updated));
    assert_eq!(installed.cached_records, 3);

    let clean = prepared_directory().await;
    let cold = mappings::isolated_database(clean.path()).await;
    let rebuilt = Arc::new(
        MappingStore::open(cold.pool(), &clean.path().join("mappings"))
            .await
            .unwrap(),
    );
    add_git_source(&rebuilt, &server.remote).await;
    MappingUpdates::new(rebuilt.clone())
        .poll_due(time::OffsetDateTime::now_utc() + time::Duration::SECOND)
        .await
        .unwrap();
    overlay(&rebuilt).await;
    let keys = ResolveMappingUnits {
        expected_fingerprint: None,
        unit_keys: (1..=5)
            .flat_map(|id| [format!("a://{id}"), format!("b://{id}")])
            .collect(),
    };
    let incremental = restarted.resolve_units(keys.clone()).await.unwrap();
    let full = rebuilt.resolve_units(keys).await.unwrap();
    let selected = full
        .units
        .iter()
        .flat_map(|unit| &unit.claim_ids)
        .collect::<BTreeSet<_>>();
    assert!(selected.contains(&claim_id("a://1 <=> b://5")));
    assert!(!selected.contains(&kept));
    assert_eq!(incremental.units, full.units);
    assert_eq!(incremental.diagnostics, full.diagnostics);
    assert_eq!(restarted.state().await.unwrap().records, 4);
    cold.shutdown().await.unwrap();
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn local_exports_hold_authored_mappings_but_not_exclusions() {
    let directory = prepared_directory().await;
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    server.commit("a://1 <=> b://1").await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    add_git_source(&store, &server.remote).await;
    MappingUpdates::new(store.clone())
        .poll_due(time::OffsetDateTime::now_utc() + time::Duration::seconds(1))
        .await
        .unwrap();
    assert_eq!(store.export_local().await.unwrap(), "");
    let saved = store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: "# Same work\nc://1 <=> d://1\n\n# Different works\nc://2 !<=> d://2".into(),
            replaces: None,
        })
        .await
        .unwrap();
    store
        .decide(DecideMapping {
            expected_fingerprint: saved.fingerprint,
            claim_id: claim_id("a://1 <=> b://1"),
            rejected: true,
        })
        .await
        .unwrap();
    let exported = store.export_local().await.unwrap();
    let records = trakkin_mappings_language::parse(&exported)
        .unwrap()
        .into_records();
    let statements = records
        .iter()
        .map(|record| record.canonical_statement())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        statements,
        ["c://1 <=> d://1", "c://2 !<=> d://2"]
            .map(String::from)
            .into()
    );
    assert!(exported.contains("# Same work\n"));
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn bundled_collections_follow_v1_and_can_move_to_other_repositories() {
    let directory = prepared_directory().await;
    let database = trakkin::storage::database::DatabaseRuntime::start(directory.path())
        .await
        .unwrap();
    let store = Arc::new(
        MappingStore::open(database.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    let sources = store.sources().await.unwrap().sources;
    assert_eq!(sources.len(), 3);
    let video = GitServer::open(&directory.path().join("video")).await;
    let print = GitServer::open(&directory.path().join("print")).await;
    let mut revisions = Vec::new();
    for (source, (name, collection, statement)) in sources[1..].iter().zip([
        ("video", &video, "a://1 <=> b://1"),
        ("print", &print, "c://2 <=> d://2"),
    ]) {
        let url = format!("https://github.com/trakkin/trakkin-mappings-{name}.git");
        assert_eq!(source.url.as_deref(), Some(url.as_str()));
        assert_eq!(source.branch.as_deref(), Some("v1"));
        revisions.push(collection.commit(statement).await);
        store
            .save_source(SaveMappingSource {
                expected_fingerprint: store.state().await.unwrap().fingerprint,
                id: Some(source.id.clone()),
                display_name: source.display_name.clone(),
                url: collection.remote.clone(),
                branch: "main".into(),
                interval_minutes: Some(1),
                enabled: true,
            })
            .await
            .unwrap();
    }
    let updates = MappingUpdates::new(store.clone());
    updates
        .poll_due(time::OffsetDateTime::now_utc() + time::Duration::seconds(1))
        .await
        .unwrap();
    let installed = store.sources().await.unwrap().sources;
    for (source, revision) in installed[1..].iter().zip(&revisions) {
        assert_eq!(
            source.revision.as_ref(),
            Some(revision),
            "{:?}",
            source.last_error
        );
        assert_eq!(source.cached_records, 1);
    }
    store
        .delete_source(TargetMappingSource {
            id: sources[1].id.clone(),
            expected_fingerprint: store.state().await.unwrap().fingerprint,
        })
        .await
        .unwrap();
    let page = store.query(mapping_query()).await.unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].canonical_statement, "c://2 <=> d://2");
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_source_without_an_interval_is_only_checked_on_request() {
    let directory = prepared_directory().await;
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    server.commit("a://1 <=> b://1").await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    let source = add_git_source(&store, &server.remote).await;
    let updates = MappingUpdates::new(store.clone());
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    updates.poll_due(now).await.unwrap();
    store
        .save_source(SaveMappingSource {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            id: Some(source.clone()),
            display_name: "Reviewed corpus".into(),
            url: server.remote.clone(),
            branch: "main".into(),
            interval_minutes: None,
            enabled: true,
        })
        .await
        .unwrap();
    let revision = server.commit("a://2 <=> b://2").await;
    let later = now + time::Duration::weeks(1);
    updates.poll_due(later).await.unwrap();
    let waiting = mapping_source(&store, &source).await;
    assert_eq!(waiting.next_check_at, None);
    assert_ne!(waiting.revision.as_ref(), Some(&revision));

    store
        .refresh_source(TargetMappingSource {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            id: source.clone(),
        })
        .await
        .unwrap();
    updates.poll_due(later).await.unwrap();
    let checked = mapping_source(&store, &source).await;
    assert_eq!(checked.revision, Some(revision));
    assert_eq!(checked.next_check_at, None);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn moving_a_source_to_another_repository_replaces_its_mappings() {
    let directory = prepared_directory().await;
    let (first_remote, second_remote) = (tempdir().unwrap(), tempdir().unwrap());
    let first = GitServer::open(first_remote.path()).await;
    let second = GitServer::open(second_remote.path()).await;
    first.commit("a://1 <=> b://1").await;
    let moved_revision = second.commit("c://1 <=> d://1").await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    let source = add_git_source(&store, &first.remote).await;
    let updates = MappingUpdates::new(store.clone());
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    updates.poll_due(now).await.unwrap();
    let before = store.state().await.unwrap();
    assert_eq!(before.active, 1);
    let pending = store
        .save_source(SaveMappingSource {
            expected_fingerprint: before.fingerprint,
            id: Some(source.clone()),
            display_name: "Reviewed corpus".into(),
            url: second.remote.clone(),
            branch: "main".into(),
            interval_minutes: Some(1),
            enabled: true,
        })
        .await
        .unwrap();
    assert_ne!(pending.evaluation_revision, before.evaluation_revision);
    assert_eq!(pending.active, 0);
    assert!(store.query(mapping_query()).await.unwrap().items.is_empty());
    let awaiting = mapping_source(&store, &source).await;
    assert_eq!(awaiting.cached_records, 0);
    assert!(awaiting.last_updated_at.is_none());
    updates
        .poll_due(now + time::Duration::seconds(1))
        .await
        .unwrap();
    let moved = mapping_source(&store, &source).await;
    assert_eq!(moved.cached_records, 1);
    assert_eq!(moved.revision.as_deref(), Some(moved_revision.as_str()));
    assert_eq!(moved.consecutive_failures, 0);
    let page = store.query(mapping_query()).await.unwrap();
    let statements = page
        .items
        .iter()
        .map(|item| item.canonical_statement.as_str())
        .collect::<Vec<_>>();
    assert_eq!(statements, ["c://1 <=> d://1"]);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn moving_a_mapping_between_shards_preserves_its_meaning() {
    let directory = prepared_directory().await;
    let remote = tempdir().unwrap();
    let server = GitServer::open(remote.path()).await;
    let manifest = "version = 1\ninstance = \"fixture\"\nlicenses = [\"CC0-1.0\"]\n[namespaces]\na = {}\nb = {}\n";
    let record = "a://1 <=> b://1\n";
    let claim = claim_id(record);
    let radix = &claim["v1:".len()..][..1];
    let publish = |shard: String| {
        BTreeMap::from([
            ("manifest.toml".to_owned(), manifest.to_owned()),
            (shard, record.to_owned()),
        ])
    };
    server
        .commit_files(publish("mappings/a+b/12/3.trk".into()))
        .await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = Arc::new(
        MappingStore::open(database.pool(), &directory.path().join("mappings"))
            .await
            .unwrap(),
    );
    let source = add_git_source(&store, &server.remote).await;
    let updates = MappingUpdates::new(store.clone());
    let now = time::OffsetDateTime::now_utc() + time::Duration::seconds(1);
    updates.poll_due(now).await.unwrap();
    let before = store.query(mapping_query()).await.unwrap();
    assert_eq!(before.items[0].claim_id, claim);
    let revision = store.state().await.unwrap().evaluation_revision;
    let relocated = server
        .commit_files(publish(format!("mappings/a+b/12/3{radix}.trk")))
        .await;
    updates
        .poll_due(now + time::Duration::seconds(61))
        .await
        .unwrap();
    assert_eq!(
        mapping_source(&store, &source).await.revision,
        Some(relocated.clone())
    );
    assert_eq!(store.state().await.unwrap().evaluation_revision, revision);
    assert_eq!(
        store.query(mapping_query()).await.unwrap().items,
        before.items
    );
    let mut duplicate = publish(format!("mappings/a+b/12/3{radix}.trk"));
    duplicate.insert("mappings/a+b/45/6.trk".into(), record.into());
    server.commit_files(duplicate).await;
    updates
        .poll_due(now + time::Duration::seconds(122))
        .await
        .unwrap();
    let failed = mapping_source(&store, &source).await;
    assert!(failed.last_error.is_some());
    assert_eq!(failed.revision, Some(relocated));
    assert_eq!(
        store.query(mapping_query()).await.unwrap().items,
        before.items
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_new_evaluator_rebuilds_stored_mappings_when_the_catalog_opens() {
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let pool = database.pool();
    let root = directory.path().join("mappings");
    let store = MappingStore::open(pool.clone(), &root).await.unwrap();
    store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: "a://1 <=> b://2".into(),
            replaces: None,
        })
        .await
        .unwrap();
    let expected = store.resolve_content(&["a://1".into()]).await.unwrap();
    drop(store);
    sqlx::query("UPDATE mapping_evaluation SET evaluator = 0, revision = repeat('0', 64)")
        .execute(&pool)
        .await
        .unwrap();

    let store = MappingStore::open(pool, &root).await.unwrap();
    let resolved = store.resolve_content(&["a://1".into()]).await.unwrap();
    assert_eq!(resolved.revision, expected.revision);
    assert_eq!(resolved.meanings.len(), 1);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn invalid_stored_records_quarantine_only_their_component_even_after_a_cache_hit() {
    let directory = prepared_directory().await;
    let database = mappings::isolated_database(directory.path()).await;
    let store = MappingStore::open(database.pool(), &directory.path().join("mappings"))
        .await
        .unwrap();
    store
        .save(SaveMapping {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: "a://1 <=> b://1\n\na://1 <=> c://1\n\nd://1 <=> e://1".into(),
            replaces: None,
        })
        .await
        .unwrap();
    let request = || ResolveMappingUnits {
        expected_fingerprint: None,
        unit_keys: vec!["a://1".into(), "d://1".into()],
    };
    assert_eq!(
        store.resolve_units(request()).await.unwrap().units[0]
            .claim_ids
            .len(),
        2
    );
    let broken = claim_id("a://1 <=> c://1");
    sqlx::query(
        r#"
UPDATE mapping_shards SET content = convert_to('not a mapping', 'UTF8')
WHERE source_id = 'local' AND path = $1
"#,
    )
    .bind(broken)
    .execute(&database.pool())
    .await
    .unwrap();
    let resolved = store.resolve_units(request()).await.unwrap();
    assert!(resolved.units[0].claim_ids.is_empty());
    assert_eq!(resolved.units[1].claim_ids[0], claim_id("d://1 <=> e://1"));
    assert_eq!(resolved.diagnostics.len(), 1);
    assert!(resolved.diagnostics[0].contains("a://1"));
    database.shutdown().await.unwrap();
}
