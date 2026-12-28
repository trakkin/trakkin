use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use serde_json::json;
use trakkin::{
    adapters::provider::library::{
        Error, Gateway, ItemPage, ItemResult, Lookup, SourceTarget, Write, WriteOutcome,
    },
    models::{
        auth::OWNER_ID,
        catalog::{
            CapabilityProfile, ContentAddress, Extent, Field, FieldProfile, FieldValue, Item,
            ItemValue, MetadataField, Profile, State,
        },
        mappings::SaveMapping,
        schedule::Schedule,
        sync::{AttemptAction, ReviewDecision},
    },
    services::{
        catalog::CatalogService,
        sync::{
            FindingKind, PolicyDraft, PreviewRequest, ProgressCounting, Resolver, Rules, Selected,
            Selection,
        },
    },
    storage::{
        catalog::{Browse, CatalogStore},
        sync::{RunStatus, WriteStatus},
    },
};
use trakkin_provider_sdk::common::ScalarValue;
use uuid::Uuid;

use crate::support::{
    catalog::{self, Chip, filter_query},
    sync,
};

const FIRST: Uuid = catalog::SOURCE;
const SECOND: Uuid = Uuid::from_u128(23);
const TRACKER: Uuid = catalog::DESTINATION;
const BOOK: &str = "reader.private://instance-a/collection/57";
const COUNTER: &str = "tracker.private://instance-b/counter/42";

#[derive(Default)]
struct Fixture {
    partial: AtomicBool,
    extra_sheet: AtomicBool,
    conflicting_address: AtomicBool,
    shared_address: AtomicBool,
    tracker_progress: Mutex<u32>,
    writes: AtomicUsize,
}

#[derive(Default)]
struct HistoryFixture {
    calls: AtomicUsize,
    receipt: bool,
    observed: AtomicUsize,
    stuck: AtomicUsize,
}

#[tonic::async_trait]
impl Gateway for Fixture {
    async fn list_items(
        &self,
        target: &SourceTarget,
        _: Option<String>,
        _: u32,
    ) -> Result<ItemPage, Error> {
        let partial = target.id == FIRST && self.partial.load(Ordering::SeqCst);
        let mut items = match target.id {
            FIRST if partial => vec![sheet(1)],
            FIRST => {
                let mut sheets: Vec<_> = [1, 2, 4, 5, 6, 8].into_iter().map(sheet).collect();
                if self.extra_sheet.load(Ordering::SeqCst) {
                    sheets.push(sheet(3));
                }
                if self.conflicting_address.load(Ordering::SeqCst) {
                    sheets[1].addresses.push(ContentAddress::reference(
                        "library.private://different-sheet",
                    ));
                }
                sheets
            }
            SECOND => [5, 8, 9, 10].into_iter().map(sheet).collect(),
            TRACKER => vec![counter(*self.tracker_progress.lock().unwrap())],
            _ => Vec::new(),
        };
        if self.shared_address.load(Ordering::SeqCst)
            && let Some(item) = items
                .iter_mut()
                .find(|item| matches!((target.id, item.key.as_str()), (FIRST, "2") | (SECOND, "9")))
        {
            item.addresses
                .push(ContentAddress::reference("library.private://shared-id"));
        }
        Ok(ItemPage {
            items,
            cursor: None,
            complete: !partial,
        })
    }

    async fn get_items(
        &self,
        target: &SourceTarget,
        _: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        assert_eq!(target.id, TRACKER);
        let item = counter(*self.tracker_progress.lock().unwrap());
        Ok(BTreeMap::from([(
            item.key.clone(),
            ItemResult::Found(Box::new(item)),
        )]))
    }

    async fn describe(&self, target: &SourceTarget) -> Result<Profile, Error> {
        if target.id != TRACKER {
            return Ok(Profile {
                identity_namespaces: ["reader.private".into(), "library.private".into()].into(),
                capability_profiles: vec![CapabilityProfile {
                    id: "sheet".into(),
                    fields: vec![FieldProfile {
                        field: Field::Completed,
                        writable: false,
                        clearable: false,
                        list: None,
                        note_limit: None,
                        scale: None,
                    }],
                    removable: false,
                    creatable: false,
                    append_history: false,
                }],
                ..Default::default()
            });
        }
        Ok(Profile {
            identity_namespaces: ["tracker.private".into()].into(),
            capability_profiles: vec![CapabilityProfile {
                id: "collection".into(),
                fields: vec![FieldProfile {
                    field: axis(),
                    writable: true,
                    clearable: false,
                    list: None,
                    note_limit: None,
                    scale: None,
                }],
                removable: false,
                creatable: true,
                append_history: false,
            }],
            maximum_writes: 1,
            ..Default::default()
        })
    }

    async fn lookup(&self, _: &SourceTarget, _: Vec<String>) -> Result<Vec<Lookup>, Error> {
        Ok(Vec::new())
    }

    async fn write_batch(
        &self,
        target: &SourceTarget,
        writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        let [write] = writes
            .try_into()
            .unwrap_or_else(|_: Vec<_>| panic!("expected one write"));
        assert_eq!(target.id, TRACKER);
        assert_eq!(write.item, "42");
        self.writes.fetch_add(1, Ordering::SeqCst);
        let [
            FieldValue {
                field,
                value: Some(ItemValue::Count(progress)),
                ..
            },
        ] = write.fields.as_slice()
        else {
            panic!("unexpected write")
        };
        assert_eq!(*field, axis());
        *self.tracker_progress.lock().unwrap() = *progress;
        Ok(BTreeMap::from([(
            write.item,
            WriteOutcome::Uncertain("response lost after applying".into()),
        )]))
    }
}

#[tokio::test]
async fn browsing_siblings_preserves_source_scoped_ancestors_across_pages() {
    let (_dir, database) = catalog::seeded_database().await;
    let store = CatalogStore::new(database.pool());
    let target = store.target(FIRST).await.unwrap();
    let other = store.target(TRACKER).await.unwrap();
    let mut unrelated = sheet(1);
    unrelated.title = "Another library".into();
    store.record(&other, &unrelated).await.unwrap();

    store.queue(OWNER_ID, FIRST).await.unwrap();
    let scan = store.claim().await.unwrap().unwrap();
    let items: Vec<_> = (1..=103)
        .map(|number| {
            let mut item = sheet(number);
            item.order = vec![i64::from(number)];
            item.parent = match number {
                1 => None,
                2 => Some("1".into()),
                _ => Some("2".into()),
            };
            item
        })
        .collect();
    store
        .put_page(
            &target,
            scan.id,
            &items,
            &[],
            Some(trakkin::storage::catalog::ScanStatus::Complete),
        )
        .await
        .unwrap();
    let query = |cursor| Browse {
        parent: Some("2".into()),
        descendants: true,
        search: None,
        filter: Some(filter_query(
            "all",
            &[("parentKey", "eq", &["2"]), ("completed", "eq", &["true"])],
        )),
        limit: Some(100),
        cursor,
    };
    let first = store.browse(OWNER_ID, FIRST, query(None)).await.unwrap();
    assert_eq!(first.entries.len(), 100);
    let mut changed = query(first.next_cursor.clone());
    changed.filter = Some(filter_query("all", &[("parentKey", "eq", &["2"])]));
    assert!(matches!(
        store.browse(OWNER_ID, FIRST, changed).await,
        Err(trakkin::storage::catalog::Error::Invalid(_))
    ));
    let last = store
        .browse(OWNER_ID, FIRST, query(first.next_cursor))
        .await
        .unwrap();
    assert_eq!(last.entries.len(), 1);
    assert!(last.next_cursor.is_none());
    for (index, entry) in first.entries.iter().chain(&last.entries).enumerate() {
        assert_eq!(entry.item.key, (index + 3).to_string());
        assert_eq!(
            entry
                .ancestors
                .iter()
                .map(|ancestor| ancestor.title.as_str())
                .collect::<Vec<_>>(),
            ["Sheet 1", "Sheet 2"]
        );
    }
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn catalog_filters_combine_typed_values_and_groups() {
    let (_dir, database) = catalog::seeded_database().await;
    let store = CatalogStore::new(database.pool());
    let target = store.target(FIRST).await.unwrap();
    let mut item = sheet(1);
    item.metadata.insert(
        "year".into(),
        MetadataField {
            label: "Release year".into(),
            values: vec![ScalarValue::Integer(2023)],
        },
    );
    item.metadata.insert(
        "media.format".into(),
        MetadataField {
            label: "Format".into(),
            values: vec![
                ScalarValue::Text("Special".into()),
                ScalarValue::Text("Movie".into()),
            ],
        },
    );
    item.metadata.insert(
        "original".into(),
        MetadataField {
            label: "Original".into(),
            values: vec![ScalarValue::Boolean(false)],
        },
    );
    item.metadata.insert(
        "price".into(),
        MetadataField {
            label: "Price".into(),
            values: vec![ScalarValue::Decimal("1.0000000000000000001".into())],
        },
    );
    item.state.as_mut().unwrap().fields.push(FieldValue {
        field: Field::Started,
        value: Some(ItemValue::Instant(0)),
        changed_at: None,
    });
    item.state.as_mut().unwrap().fields.push(FieldValue {
        field: Field::Rating,
        value: Some(ItemValue::Rating("8.75".into())),
        changed_at: None,
    });
    store.record(&target, &item).await.unwrap();
    let mut other = sheet(2);
    other.metadata.insert(
        "year".into(),
        MetadataField {
            label: "Year code".into(),
            values: vec![ScalarValue::Text("2023".into())],
        },
    );
    store.record(&target, &other).await.unwrap();
    let filters = store.filters(OWNER_ID, FIRST).await.unwrap();
    assert!(
        !filters
            .iter()
            .any(|field| matches!(field.name.as_str(), "kind" | "year" | "capabilityProfile"))
    );
    let year = filters
        .iter()
        .find(|field| field.name == "integer:year")
        .unwrap();
    assert_eq!(year.label, "Release year");
    let operators: Vec<_> = year.operators.iter().map(|op| json!(op.name)).collect();
    assert_eq!(
        operators,
        ["eq", "ne", "ge", "le", "bt", "il", "ni", "nl", "nn"]
    );
    assert!(filters.iter().any(|field| field.name == "text:year"));
    assert!(
        !store
            .filters(OWNER_ID, TRACKER)
            .await
            .unwrap()
            .iter()
            .any(|field| field.name.contains(':'))
    );
    assert!(store.filters(Uuid::new_v4(), FIRST).await.is_err());
    let cases: &[(&str, &[Chip])] = &[
        ("all", &[("key", "eq", &["1"]), ("parentKey", "nl", &[])]),
        ("all", &[("rating", "nn", &[])]),
        ("all", &[("rating", "il", &["7", "8.75"])]),
        ("all", &[("started", "eq", &["1970-01-01"])]),
        ("all", &[("started", "ni", &["1990-01-01", "2001-01-01"])]),
        ("all", &[("integer:year", "eq", &["2023"])]),
        ("all", &[("integer:year", "il", &["2018", "2023"])]),
        ("all", &[("text:media.format", "ct", &["mov"])]),
        ("all", &[("boolean:original", "eq", &["false"])]),
        (
            "all",
            &[("decimal:price", "eq", &["1.0000000000000000001"])],
        ),
        ("all", &[("decimal:price", "ni", &["1", "2.50"])]),
        ("all", &[("text:year", "nl", &[])]),
        (
            "any",
            &[("integer:year", "nn", &[]), ("completed", "eq", &["false"])],
        ),
        (
            "all",
            &[
                ("rating", "gt", &["8.7"]),
                ("integer:year", "bt", &["2020", "2025"]),
            ],
        ),
        (
            "all",
            &[
                ("integer:year", "ge", &["2020"]),
                ("text:media.format", "eq", &["Movie"]),
            ],
        ),
    ];
    for (mode, chips) in cases {
        let filter = filter_query(mode, chips);
        let page = store
            .browse(
                OWNER_ID,
                FIRST,
                Browse {
                    parent: None,
                    descendants: false,
                    search: None,
                    filter: Some(filter.clone()),
                    limit: None,
                    cursor: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(page.entries.len(), 1, "{filter}");
        assert_eq!(page.entries[0].item.key, "1");
    }
    item.state.as_mut().unwrap().tracked = false;
    store.record(&target, &item).await.unwrap();
    let remaining = store.filters(OWNER_ID, FIRST).await.unwrap();
    assert_eq!(
        remaining
            .iter()
            .filter(|field| field.name.contains(':'))
            .map(|field| field.name.as_str())
            .collect::<Vec<_>>(),
        ["text:year"]
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn catalog_patterns_and_lists_match_values_not_joined_strings() {
    let (_dir, database) = catalog::seeded_database().await;
    let store = CatalogStore::new(database.pool());
    let target = store.target(FIRST).await.unwrap();
    for (id, title, references, genres) in [
        (
            1,
            "100%_été?",
            vec!["film.example://abc/1", "other.example://A"],
            vec!["Drama", "Science Fiction"],
        ),
        (2, "1000-éto!", vec!["film.example://abc/2"], vec!["Comedy"]),
        (3, "100%_été*", vec![], vec![]),
    ] {
        let mut item = sheet(id);
        item.title = title.into();
        item.order = vec![i64::from(id)];
        item.addresses = references
            .into_iter()
            .map(ContentAddress::reference)
            .collect();
        if !genres.is_empty() {
            item.metadata.insert(
                "genres".into(),
                MetadataField {
                    label: "Genres".into(),
                    values: genres
                        .into_iter()
                        .map(|value| ScalarValue::Text(value.into()))
                        .collect(),
                },
            );
        }
        store.record(&target, &item).await.unwrap();
    }
    let cases: &[(Chip, &str)] = &[
        (("title", "ol", &["100%_?t??"]), "13"),
        (("title", "ol", &[r"*\?"]), "1"),
        (("title", "ol", &[r"*\*"]), "3"),
        (("title", "ct", &["*"]), "3"),
        (("title", "ne", &["1000-\u{c9}TO!"]), "13"),
        (("key", "il", &["1", "3"]), "13"),
        (("key", "ol", &["??"]), ""),
        (("reference", "eq", &["film.example"]), ""),
        (("reference", "eq", &["film.example://abc/1"]), "1"),
        (("reference", "eq", &["other.example://a"]), ""),
        (("reference", "ne", &["other.example://A"]), "2"),
        (("reference", "ct", &["abc/"]), "12"),
        (("reference", "ol", &["other.example://*"]), "1"),
        (("reference", "ol", &["*/2"]), "2"),
        (("reference", "ol", &["film.example://*/?"]), "12"),
        (("reference", "ol", &["*1*other*"]), ""),
        (
            (
                "reference",
                "il",
                &["other.example://A", "film.example://abc/2"],
            ),
            "12",
        ),
        (("reference", "ni", &["other.example://A", "missing"]), "2"),
        (("reference", "nl", &[]), "3"),
        (("reference", "nn", &[]), "12"),
        (("text:genres", "ne", &["drama"]), "2"),
        (("text:genres", "ol", &["sci*"]), "1"),
        (("text:genres", "ol", &["*tion"]), "1"),
        (("text:genres", "ol", &["sci*?ion"]), "1"),
        (("text:genres", "il", &["action", "DRAMA"]), "1"),
        (("text:genres", "ni", &["action", "DRAMA"]), "2"),
        (("text:genres", "nl", &[]), "3"),
    ];
    for (chip, expected) in cases {
        let filter = filter_query("all", &[*chip]);
        let page = store
            .browse(
                OWNER_ID,
                FIRST,
                Browse {
                    parent: None,
                    descendants: true,
                    search: None,
                    filter: Some(filter.clone()),
                    limit: None,
                    cursor: None,
                },
            )
            .await
            .unwrap_or_else(|error| panic!("{filter}: {error}"));
        assert_eq!(
            page.entries
                .into_iter()
                .map(|entry| entry.item.key)
                .collect::<String>(),
            *expected,
            "{filter}"
        );
    }
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn resolves_private_structural_addresses_and_recovers_an_uncertain_write_once() {
    let (directory, database) = catalog::seeded_database().await;
    catalog::seed_source(&database.pool(), SECOND).await;
    let user_id = OWNER_ID;
    let gateway = Arc::new(Fixture::default());
    let service = sync::open(&database, directory.path(), gateway.clone()).await;
    let catalog = &service.catalog;
    let store = &catalog.store;
    sync::scan(catalog, [FIRST, SECOND, TRACKER]).await;
    let cases: &[(Uuid, &str, &[Chip], usize)] = &[
        (FIRST, "Sheet %", &[], 0),
        (FIRST, "sheet", &[("completed", "eq", &["true"])], 6),
        (FIRST, "sheet", &[("completed", "eq", &["false"])], 0),
        (FIRST, "", &[("key", "il", &["1", "2", "42"])], 2),
        (FIRST, "Sheet 1", &[("key", "il", &["1", "2"])], 1),
        (
            FIRST,
            "",
            &[("rating", "nl", &[]), ("completed", "eq", &["true"])],
            6,
        ),
        (
            FIRST,
            "",
            &[
                ("title", "ol", &["sheet*"]),
                ("hasChildren", "eq", &["false"]),
            ],
            6,
        ),
        (FIRST, "", &[("hasChildren", "ne", &["false"])], 0),
        (TRACKER, "", &[("progress:position", "eq", &["0"])], 1),
        (TRACKER, "", &[("reference", "eq", &[COUNTER])], 1),
        (TRACKER, "", &[("key", "eq", &["42"])], 1),
    ];
    for (source, text, chips, expected) in cases {
        let filter = (!chips.is_empty()).then(|| filter_query("all", chips));
        let page = store
            .browse(
                user_id,
                *source,
                Browse {
                    parent: None,
                    descendants: true,
                    search: Some((*text).into()),
                    filter,
                    limit: None,
                    cursor: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(page.entries.len(), *expected, "{text} {chips:?}");
    }
    gateway.partial.store(true, Ordering::SeqCst);
    catalog.store.queue(user_id, FIRST).await.unwrap();
    assert!(catalog.scan_next().await.unwrap());
    assert_eq!(
        catalog.store.items(user_id, &[FIRST]).await.unwrap().len(),
        6
    );

    let mappings = &service.preview.mappings;
    let saved = mappings
        .save(SaveMapping {
            expected_fingerprint: mappings.state().await.unwrap().fingerprint,
            record: format!(
                "{BOOK} :: sheet(order=published, sheet=1..10) <=> {COUNTER} :: step(step=1..10)"
            ),
            replaces: None,
        })
        .await
        .unwrap();

    for (counting, expected) in [
        (ProgressCounting::Contiguous, 2),
        (ProgressCounting::Highest, 10),
        (ProgressCounting::Cumulative, 8),
    ] {
        let preview = service
            .preview
            .preview(user_id, &request(counting))
            .await
            .unwrap();
        assert_eq!(
            preview.writes.len(),
            1,
            "{counting:?}: {:?}",
            preview.findings
        );
        assert_eq!(
            preview.writes[0].fields[0].value,
            Some(ItemValue::Count(expected))
        );
        assert_eq!(
            preview.writes[0]
                .contributors
                .iter()
                .any(|value| value.source == SECOND),
            counting != ProgressCounting::Contiguous
        );
        assert_eq!(gateway.writes.load(Ordering::SeqCst), 0);
    }
    let policy = service
        .save_policy(
            user_id,
            None,
            PolicyDraft {
                name: "Merge fixture".into(),
                enabled: true,
                review: true,
                schedule: Schedule::Manual,
                request: request(ProgressCounting::Contiguous),
            },
        )
        .await
        .unwrap();
    let queued = service.start(user_id, policy.id, true).await.unwrap();
    assert_eq!(queued.run.status, RunStatus::Queued);
    assert!(queued.writes.is_empty());
    assert!(service.plan_next().await.unwrap());
    let run = service.store.run(user_id, queued.run.id).await.unwrap();
    assert_ne!(queued.run.review_token, run.run.review_token);
    assert_eq!(run.run.status, RunStatus::Previewed);
    *gateway.tracker_progress.lock().unwrap() = 1;
    let status = service
        .store
        .review(
            user_id,
            run.run.id,
            run.run.review_token,
            None,
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    assert_eq!(status.run.status, RunStatus::Applying);
    assert!(service.execute_next().await.unwrap());
    let revised = service.store.run(user_id, run.run.id).await.unwrap();
    assert_eq!(revised.run.status, RunStatus::AwaitingReview);
    assert_ne!(run.run.review_token, revised.run.review_token);
    assert!(
        service
            .store
            .review(
                user_id,
                run.run.id,
                run.run.review_token,
                None,
                ReviewDecision::Approve
            )
            .await
            .is_err()
    );
    assert_eq!(
        revised.writes[0].document.before[0].value,
        Some(ItemValue::Count(1))
    );
    assert_eq!(gateway.writes.load(Ordering::SeqCst), 0);
    service
        .store
        .review(
            user_id,
            run.run.id,
            revised.run.review_token,
            None,
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    assert!(service.execute_next().await.unwrap());
    let confirmed = service.store.run(user_id, run.run.id).await.unwrap();
    assert_eq!(confirmed.writes[0].status, WriteStatus::Applied);
    assert_eq!(gateway.writes.load(Ordering::SeqCst), 1);
    assert!(!service.execute_next().await.unwrap());
    assert!(
        service
            .preview
            .preview(user_id, &request(ProgressCounting::Contiguous))
            .await
            .unwrap()
            .writes
            .is_empty()
    );
    let stale_addresses = service.start(user_id, policy.id, true).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    gateway.partial.store(false, Ordering::SeqCst);
    gateway.extra_sheet.store(true, Ordering::SeqCst);
    service.catalog.store.queue(user_id, FIRST).await.unwrap();
    assert!(service.catalog.scan_next().await.unwrap());
    assert!(
        service
            .store
            .review(
                user_id,
                stale_addresses.run.id,
                service
                    .store
                    .run(user_id, stale_addresses.run.id)
                    .await
                    .unwrap()
                    .run
                    .review_token,
                None,
                ReviewDecision::Approve
            )
            .await
            .is_err()
    );
    let extended = service
        .preview
        .preview(user_id, &request(ProgressCounting::Contiguous))
        .await
        .unwrap();
    assert_eq!(
        extended.writes[0].fields[0].value,
        Some(ItemValue::Count(6))
    );
    assert_eq!(
        service
            .preview
            .mappings
            .state()
            .await
            .unwrap()
            .evaluation_revision,
        saved.evaluation_revision
    );

    let stale_mappings = service.start(user_id, policy.id, true).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    service
        .preview
        .mappings
        .save(SaveMapping {
            expected_fingerprint: saved.fingerprint,
            record: format!(
                "library.private://different-sheet <=> {BOOK} :: sheet(order=published, sheet=9)"
            ),
            replaces: None,
        })
        .await
        .unwrap();
    assert!(
        service
            .store
            .review(
                user_id,
                stale_mappings.run.id,
                service
                    .store
                    .run(user_id, stale_mappings.run.id)
                    .await
                    .unwrap()
                    .run
                    .review_token,
                None,
                ReviewDecision::Approve
            )
            .await
            .is_err()
    );
    gateway.conflicting_address.store(true, Ordering::SeqCst);
    service.catalog.store.queue(user_id, FIRST).await.unwrap();
    assert!(service.catalog.scan_next().await.unwrap());
    let conflict = service
        .preview
        .preview(user_id, &request(ProgressCounting::Contiguous))
        .await
        .unwrap();
    assert!(conflict.writes.is_empty());
    assert!(
        conflict
            .findings
            .summaries()
            .any(|finding| finding.kind == FindingKind::MappingDiagnostic
                && finding.source_id == Some(FIRST))
    );
    gateway.conflicting_address.store(false, Ordering::SeqCst);
    gateway.shared_address.store(true, Ordering::SeqCst);
    sync::scan(catalog, [FIRST, SECOND]).await;
    let shared = service
        .preview
        .preview(user_id, &request(ProgressCounting::Contiguous))
        .await
        .unwrap();
    assert!(shared.writes.is_empty());
    for source in [FIRST, SECOND] {
        assert!(
            shared
                .findings
                .summaries()
                .any(|finding| finding.kind == FindingKind::MappingDiagnostic
                    && finding.source_id == Some(source))
        );
    }
    database.shutdown().await.unwrap();
}

fn request(progress_counting: ProgressCounting) -> PreviewRequest {
    PreviewRequest {
        sources: vec![FIRST, SECOND],
        destinations: vec![TRACKER],
        memberships: Vec::new(),
        progress_counting,
        rules: Rules {
            create_entries: true,
            derive_status: false,
            ..Rules::default()
        },
        selections: vec![Selected {
            data: Selection::Progress,
            resolver: Resolver::Union,
        }],
    }
}

fn axis() -> Field {
    Field::Progress {
        axis: "position".into(),
    }
}

fn sheet(number: u32) -> Item {
    Item {
        key: number.to_string(),
        title: format!("Sheet {number}"),
        capability_profile: "sheet".into(),
        addresses: vec![ContentAddress::Selection {
            selection: format!("{BOOK} :: sheet(order=published, sheet={number})"),
        }],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Some(ItemValue::Flag(true)),
                changed_at: None,
            }],
            revision: None,
        }),
        ..Default::default()
    }
}

fn counter(progress: u32) -> Item {
    Item {
        key: "42".into(),
        title: "Private study collection".into(),
        capability_profile: "collection".into(),
        addresses: vec![
            ContentAddress::reference(COUNTER),
            ContentAddress::counter(COUNTER, "step", "position"),
        ],
        extents: vec![Extent {
            axis: "position".into(),
            count: 10,
            complete: true,
        }],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: axis(),
                value: Some(ItemValue::Count(progress)),
                changed_at: None,
            }],
            revision: Some(progress.to_string()),
        }),
        ..Default::default()
    }
}

#[tonic::async_trait]
impl Gateway for HistoryFixture {
    async fn list_items(
        &self,
        _: &SourceTarget,
        _: Option<String>,
        _: u32,
    ) -> Result<ItemPage, Error> {
        Ok(ItemPage {
            items: vec![lecture()],
            cursor: None,
            complete: true,
        })
    }

    async fn get_items(
        &self,
        _: &SourceTarget,
        _: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        let mut observed = lecture();
        if self.observed.load(Ordering::SeqCst) == 3 {
            observed.addresses.clear();
        }
        Ok(BTreeMap::from([(
            "lecture".into(),
            ItemResult::Found(Box::new(observed)),
        )]))
    }

    async fn lookup(&self, _: &SourceTarget, _: Vec<String>) -> Result<Vec<Lookup>, Error> {
        Ok(Vec::new())
    }

    async fn describe(&self, target: &SourceTarget) -> Result<Profile, Error> {
        Ok(Profile {
            identity_namespaces: ["archive.private".into()].into(),
            list_events: true,
            write_events: target.id == TRACKER,
            capability_profiles: vec![CapabilityProfile {
                id: "lecture".into(),
                fields: vec![],
                removable: false,
                creatable: false,
                append_history: true,
            }],
            maximum_writes: 1,
            ..Default::default()
        })
    }

    async fn list_events(
        &self,
        target: &SourceTarget,
        _: Option<String>,
        _: u32,
        _: Option<i64>,
        _: Option<String>,
    ) -> Result<trakkin::adapters::provider::library::Events, Error> {
        use trakkin::models::catalog::{Event, EventKind, Moment};
        let seen = self.observed.load(Ordering::SeqCst);
        let events = if target.id == FIRST || seen > 0 {
            vec![Event {
                id: Some(
                    if target.id == FIRST {
                        "play-at-origin"
                    } else if seen == 1 {
                        "community:stranger"
                    } else {
                        "community:123"
                    }
                    .into(),
                ),
                item: Some("lecture".into()),
                references: lecture().references().map(str::to_owned).collect(),
                kind: EventKind::Completed,
                time: Moment::Instant(1_700_000_000_000),
                progress: None,
            }]
        } else {
            Vec::new()
        };
        Ok(trakkin::adapters::provider::library::Events {
            replay_cursor: None,
            deleted_ids: vec![],
            events,
            cursor: (self.stuck.load(Ordering::SeqCst) > 0).then(|| "private-token".into()),
        })
    }

    async fn write_batch(
        &self,
        target: &SourceTarget,
        writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        let [write] = writes
            .try_into()
            .unwrap_or_else(|_: Vec<_>| panic!("expected one write"));
        assert_eq!(target.id, TRACKER);
        assert!(write.fields.is_empty());
        assert!(write.event.as_ref().unwrap().id.is_some());
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(BTreeMap::from([(
            write.item,
            if self.receipt {
                WriteOutcome::History {
                    native_id: "community:123".into(),
                    uncertainty: Some("backdate interrupted".into()),
                }
            } else {
                WriteOutcome::Uncertain("community response was lost".into())
            },
        )]))
    }
}

#[tokio::test]
async fn deduplicates_history_ingestion_and_does_not_replay_an_uncertain_append_in_a_later_run() {
    history_case(false).await;
}

#[tokio::test]
async fn interrupted_backdate_needs_the_native_receipt_and_ingests_one_occurrence() {
    history_case(true).await;
}

#[tokio::test]
async fn history_pages_reconcile_corrections_late_plays_and_tombstones_by_occurrence() {
    use trakkin::{
        adapters::provider::library::Events,
        models::catalog::{Event, EventKind, Moment},
    };
    let (_dir, database) = catalog::seeded_database().await;
    let store = CatalogStore::new(database.pool());
    let target = store.target(FIRST).await.unwrap();
    let play = |id: &str, time| Event {
        id: Some(id.into()),
        item: Some("lecture".into()),
        references: vec![],
        kind: EventKind::Completed,
        time: Moment::Instant(time),
        progress: None,
    };
    let page = |events, deleted_ids, cursor, replay_cursor| Events {
        events,
        deleted_ids,
        cursor,
        replay_cursor,
    };
    let checkpoint = store.history_checkpoint(&target).await.unwrap();
    let stale = store.history_checkpoint(&target).await.unwrap();
    let next = store
        .commit_history_page(
            &target,
            checkpoint,
            page(
                vec![play("a", 1000), play("b", 1000)],
                vec![],
                Some("page-2".into()),
                None,
            ),
        )
        .await
        .unwrap();
    assert_eq!(next.cursor.as_deref(), Some("page-2"));
    assert!(
        store
            .commit_history_page(
                &target,
                stale,
                page(vec![play("lost", 300)], vec![], None, None)
            )
            .await
            .is_err()
    );
    let original = store
        .events(OWNER_ID, FIRST, "lecture", None)
        .await
        .unwrap();
    assert_eq!(original.events.len(), 2);
    let id = original
        .events
        .iter()
        .find(|e| e.event.id.as_deref() == Some("a"))
        .unwrap()
        .id;
    let next = store
        .commit_history_page(
            &target,
            next,
            page(vec![play("late", 5)], vec![], None, Some("v1".into())),
        )
        .await
        .unwrap();
    assert_eq!(next.replay_cursor.as_deref(), Some("v1"));
    store
        .commit_history_page(
            &target,
            next,
            page(
                vec![play("a", 100)],
                vec!["b".into()],
                None,
                Some("v2".into()),
            ),
        )
        .await
        .unwrap();
    let current = store
        .events(OWNER_ID, FIRST, "lecture", None)
        .await
        .unwrap();
    assert_eq!(current.events.len(), 2);
    assert_eq!(current.events[0].id, id);
    assert_eq!(current.events[0].event.time, Moment::Instant(100));
    assert_eq!(current.events[1].event.id.as_deref(), Some("late"));
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_stuck_history_cursor_and_failed_checkpoint_are_visible_without_replaying_events() {
    let (_dir, database) = catalog::seeded_database().await;
    let pool = database.pool();
    let gateway = Arc::new(HistoryFixture::default());
    let catalog = CatalogService {
        store: CatalogStore::new(pool.clone()),
        gateway: gateway.clone(),
    };
    let refresh = || async {
        catalog.store.queue(OWNER_ID, FIRST).await.unwrap();
        assert!(catalog.scan_next().await.unwrap());
        serde_json::to_value(
            catalog
                .store
                .latest(OWNER_ID, FIRST)
                .await
                .unwrap()
                .unwrap(),
        )
        .unwrap()
    };
    let mut guard = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE catalog_event_cursors IN SHARE MODE")
        .execute(&mut *guard)
        .await
        .unwrap();
    let cancel = async {
        loop {
            if sqlx::query_scalar::<_, bool>(
                r#"
SELECT pg_cancel_backend(pid) FROM pg_locks
WHERE relation = 'catalog_event_cursors'::regclass AND NOT granted
"#,
            )
            .fetch_optional(&pool)
            .await
            .unwrap()
                == Some(true)
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    };
    let (failed, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(refresh(), cancel)
    })
    .await
    .unwrap();
    guard.rollback().await.unwrap();
    assert_eq!(failed["status"], "complete");
    assert!(failed["historyError"].is_string(), "{failed}");
    assert_eq!(
        catalog
            .store
            .events(OWNER_ID, FIRST, "lecture", None)
            .await
            .unwrap()
            .events
            .len(),
        0
    );
    gateway.stuck.store(1, Ordering::SeqCst);
    let stuck = refresh().await;
    assert_eq!(stuck["historyPending"], true);
    assert!(stuck["historyThrough"].is_null());
    assert!(stuck["historyError"].as_str().unwrap().contains("cursor"));
    assert!(!stuck.to_string().contains("private-token"));
    gateway.stuck.store(0, Ordering::SeqCst);
    let recovered = refresh().await;
    assert!(recovered["historyError"].is_null());
    assert_eq!(recovered["historyPending"], false);
    assert_eq!(recovered["historyThrough"], 1_700_000_000_000i64);
    assert_eq!(
        catalog
            .store
            .events(OWNER_ID, FIRST, "lecture", None)
            .await
            .unwrap()
            .events
            .len(),
        1
    );
}

async fn history_case(receipt: bool) {
    let (directory, database) = catalog::seeded_database().await;
    let pool = database.pool();
    let user_id = OWNER_ID;
    let gateway = Arc::new(HistoryFixture {
        receipt,
        ..Default::default()
    });
    let service = sync::open(&database, directory.path(), gateway.clone()).await;
    let catalog = &service.catalog;
    assert!(catalog.store.schedule_scans().await.unwrap());
    assert!(catalog.scan_next().await.unwrap());
    assert!(catalog.scan_next().await.unwrap());
    catalog.store.queue(user_id, FIRST).await.unwrap();
    assert!(catalog.scan_next().await.unwrap());
    let history = catalog
        .store
        .events(user_id, FIRST, "lecture", None)
        .await
        .unwrap();
    assert_eq!(history.events.len(), 1);
    let policy = service
        .save_policy(
            user_id,
            None,
            PolicyDraft {
                name: "Merge watch history".into(),
                enabled: true,
                review: false,
                schedule: Schedule::Manual,
                request: PreviewRequest {
                    sources: vec![FIRST],
                    destinations: vec![TRACKER],
                    memberships: Vec::new(),
                    progress_counting: ProgressCounting::Contiguous,
                    rules: Rules::default(),
                    selections: vec![Selected {
                        data: Selection::History,
                        resolver: Resolver::Merge,
                    }],
                },
            },
        )
        .await
        .unwrap();
    for preview in [false, true] {
        let queued = service.start(user_id, policy.id, preview).await.unwrap();
        assert!(service.plan_next().await.unwrap());
        let run = service.store.run(user_id, queued.run.id).await.unwrap();
        assert_eq!(run.writes.len(), 1);
        assert_eq!(run.writes[0].status, WriteStatus::Review);
        assert!(!service.execute_next().await.unwrap());
        service
            .store
            .review(
                user_id,
                run.run.id,
                run.run.review_token,
                None,
                ReviewDecision::Approve,
            )
            .await
            .unwrap();
        assert!(service.execute_next().await.unwrap());
        let result = service.store.run(user_id, run.run.id).await.unwrap();
        assert_eq!(result.writes[0].status, WriteStatus::Uncertain);
        assert_eq!(gateway.calls.load(Ordering::SeqCst), 1);
        if receipt {
            let write = &result.writes[0];
            assert!(
                write
                    .error
                    .as_deref()
                    .unwrap()
                    .contains("The play may still show the date it was added.")
            );
            for (observed, status) in [
                (1, WriteStatus::Uncertain),
                (3, WriteStatus::Uncertain),
                (2, WriteStatus::Applied),
            ] {
                gateway.observed.store(observed, Ordering::SeqCst);
                service
                    .store
                    .resolve_attempt(user_id, run.run.id, write.id, 1, AttemptAction::CheckAgain)
                    .await
                    .unwrap();
                assert!(service.execute_next().await.unwrap());
                let checked = service.store.run(user_id, run.run.id).await.unwrap();
                assert_eq!(checked.writes[0].status, status);
                if status == WriteStatus::Applied {
                    assert!(
                        checked.writes[0]
                            .resolution
                            .as_deref()
                            .unwrap()
                            .contains("community:123")
                    );
                    assert_eq!(checked.run.status, RunStatus::Completed);
                }
            }
            service.catalog.store.queue(user_id, TRACKER).await.unwrap();
            assert!(service.catalog.scan_next().await.unwrap());
            let history = service
                .catalog
                .store
                .events(user_id, TRACKER, "lecture", None)
                .await
                .unwrap();
            assert_eq!(history.events.len(), 1);
            assert_eq!(history.events[0].event.id.as_deref(), Some("community:123"));
            let saved: Vec<String> = sqlx::query_scalar(
                "SELECT native_event_id FROM sync_event_dispatches WHERE write_id = $1",
            )
            .bind(write.id)
            .fetch_all(&pool)
            .await
            .unwrap();
            assert_eq!(saved, ["community:123"]);
            assert_eq!(gateway.calls.load(Ordering::SeqCst), 1);
            break;
        }
    }
}

fn lecture() -> Item {
    Item {
        key: "lecture".into(),
        capability_profile: "lecture".into(),
        title: "Fixture lecture".into(),
        addresses: vec![ContentAddress::reference(
            "archive.private://collection/lecture-123",
        )],
        state: Some(State {
            tracked: true,
            ..Default::default()
        }),
        ..Default::default()
    }
}
