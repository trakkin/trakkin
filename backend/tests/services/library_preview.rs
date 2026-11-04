#![cfg(feature = "embedded-database")]

#[path = "../support/catalog.rs"]
mod support;
#[path = "../support/sync.rs"]
mod sync;

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use trakkin::{
    adapters::provider::library::{
        Error, Gateway, ItemPage, ItemResult, Lookup, SourceTarget, Write, WriteOutcome,
    },
    models::{
        auth::OWNER_ID,
        catalog::{
            CapabilityProfile, ContentAddress, Extent, Field, FieldProfile, FieldValue, Item,
            ItemValue, Profile, State,
        },
        mappings::SaveMapping,
        schedule::Schedule,
        sync::ReviewDecision,
    },
    services::sync::{
        FindingKind, PolicyDraft, PreviewRequest, ProgressCounting, Resolver, Rules, Selected,
        Selection,
    },
    storage::{
        catalog::{Browse, CatalogStore},
        sync::{RunStatus, WriteStatus},
    },
};
use uuid::Uuid;

const FIRST: Uuid = support::SOURCE;
const SECOND: Uuid = Uuid::from_u128(23);
const TRACKER: Uuid = support::DESTINATION;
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
                    creatable: false,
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
                creatable: true,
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
    let (_dir, database) = support::seeded_database().await;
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
        limit: Some(100),
        cursor,
    };
    let first = store.browse(OWNER_ID, FIRST, query(None)).await.unwrap();
    assert_eq!(first.entries.len(), 100);
    let mut changed = query(first.next_cursor.clone());
    changed.search = Some("sheet".into());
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
async fn resolves_private_structural_addresses_and_recovers_an_uncertain_write_once() {
    let (directory, database) = support::seeded_database().await;
    support::seed_source(&database.pool(), SECOND).await;
    let user_id = OWNER_ID;
    let gateway = Arc::new(Fixture::default());
    let service = sync::open(&database, directory.path(), gateway.clone()).await;
    let catalog = &service.catalog;
    let store = &catalog.store;
    sync::scan(catalog, [FIRST, SECOND, TRACKER]).await;
    for (source, text, expected) in [
        (FIRST, "sheet", 6),
        (FIRST, "Sheet %", 0),
        (FIRST, "Sheet 1", 1),
        (TRACKER, "", 1),
    ] {
        let page = store
            .browse(
                user_id,
                source,
                Browse {
                    parent: None,
                    descendants: true,
                    search: Some(text.into()),
                    limit: None,
                    cursor: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(page.entries.len(), expected, "{text}");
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
