use std::sync::atomic::{AtomicBool, Ordering};

use trakkin::{
    adapters::provider::library::Events,
    models::{
        catalog::{Event, EventKind, Moment, MutationContract, WriteEffect},
        sync::{Operation, Protection, RecoveryRequest, RecoveryTarget},
    },
};

use super::*;

struct FirstWatch {
    limited: Uuid,
    single_view: bool,
    written: AtomicBool,
}

const FIRST: i64 = 1_700_000_000_000;

fn series() -> Item {
    Item {
        key: "series".into(),
        title: "Series".into(),
        capability_profile: "series".into(),
        addresses: vec![ContentAddress::reference("example.movies://series/1")],
        state: Some(State {
            tracked: true,
            fields: Vec::new(),
            revision: Some("added".into()),
        }),
        ..Default::default()
    }
}

impl FirstWatch {
    fn item(&self, tracked: bool, watched: bool) -> Item {
        Item {
            parent: self.single_view.then(|| "series".into()),
            key: "movie".into(),
            title: "Movie".into(),
            capability_profile: "movie".into(),
            addresses: vec![ContentAddress::reference("example.movies://movie/7")],
            state: Some(State {
                tracked,
                fields: vec![FieldValue {
                    field: Field::Completed,
                    value: Some(ItemValue::Flag(watched)),
                    changed_at: (watched && self.single_view).then_some(FIRST),
                }],
                revision: Some(format!("{tracked}/{watched}")),
            }),
            ..Default::default()
        }
    }
}

#[tonic::async_trait]
impl Gateway for FirstWatch {
    async fn list_items(
        &self,
        target: &SourceTarget,
        _: Option<String>,
        _: u32,
    ) -> Result<ItemPage, Error> {
        Ok(ItemPage {
            items: if target.id == SOURCE {
                vec![self.item(true, true)]
            } else if self.limited == SOURCE {
                vec![self.item(true, false)]
            } else {
                Vec::new()
            },
            cursor: None,
            complete: true,
        })
    }

    async fn list_events(
        &self,
        _: &SourceTarget,
        _: Option<String>,
        _: u32,
        _: Option<i64>,
        _: Option<String>,
    ) -> Result<Events, Error> {
        Ok(Events {
            events: [FIRST + 100_000, FIRST]
                .into_iter()
                .filter(|_| !self.single_view)
                .map(|time| Event {
                    id: Some(time.to_string()),
                    item: Some("movie".into()),
                    kind: EventKind::Completed,
                    time: Moment::Instant(time),
                    references: vec![],
                    progress: None,
                })
                .collect(),
            cursor: None,
            replay_cursor: None,
            deleted_ids: vec![],
        })
    }

    async fn describe(&self, target: &SourceTarget) -> Result<Profile, Error> {
        let destination = target.id == DESTINATION;
        Ok(Profile {
            list_events: !destination,
            write_events: destination,
            first_watch_only: target.id == self.limited,
            lookup_namespaces: ["example.movies".into()].into(),
            identity_namespaces: ["example.movies".into()].into(),
            maximum_writes: 1,
            mutation: Some(MutationContract {
                checks_revision: true,
                atomic: false,
                deduplicates_operations: false,
            }),
            capability_profiles: vec![
                CapabilityProfile {
                    id: "series".into(),
                    creatable: destination,
                    removable: destination,
                    append_history: false,
                    fields: Vec::new(),
                },
                CapabilityProfile {
                    id: "movie".into(),
                    creatable: destination && self.limited == DESTINATION,
                    removable: false,
                    append_history: destination,
                    fields: vec![FieldProfile {
                        field: Field::Completed,
                        writable: destination,
                        clearable: false,
                        list: None,
                        note_limit: None,
                        scale: None,
                    }],
                },
            ],
            write_effects: BTreeMap::from([(
                Selection::History,
                WriteEffect {
                    affects: [Selection::Progress].into(),
                    description: "Marks watched".into(),
                },
            )]),
            ..Default::default()
        })
    }

    async fn lookup(&self, _: &SourceTarget, refs: Vec<String>) -> Result<Vec<Lookup>, Error> {
        Ok(refs
            .into_iter()
            .map(|reference| Lookup {
                reference,
                outcome: Ok(vec![self.item(false, false)]),
            })
            .collect())
    }

    async fn get_items(
        &self,
        _: &SourceTarget,
        keys: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        let watched = self.written.load(Ordering::SeqCst);
        let item = self.item(
            self.limited == SOURCE || watched || self.single_view,
            watched,
        );
        Ok([item, series()]
            .into_iter()
            .filter(|item| keys.contains(&item.key))
            .map(|item| (item.key.clone(), ItemResult::Found(Box::new(item))))
            .collect())
    }

    async fn write_batch(
        &self,
        target: &SourceTarget,
        writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        assert_eq!(target.id, DESTINATION);
        let [write] = writes.as_slice() else { panic!() };
        assert!(write.fields.is_empty());
        assert_eq!(
            write.operation,
            if self.limited == SOURCE || self.single_view {
                Operation::AppendEvent
            } else {
                Operation::Create
            }
        );
        assert_eq!(write.event.as_ref().unwrap().time, Moment::Instant(FIRST));
        assert!(!self.written.swap(true, Ordering::SeqCst));
        Ok(BTreeMap::from([(
            "movie".into(),
            WriteOutcome::History {
                native_id: "watch:movie".into(),
                result: Ok(Box::new(self.item(true, true))),
            },
        )]))
    }
}

#[tokio::test]
async fn first_watch_takes_precedence_over_progress_in_either_direction() {
    sync_first_watch(SOURCE, &[Selection::Progress, Selection::History], false).await;
    sync_first_watch(
        DESTINATION,
        &[Selection::Progress, Selection::History],
        false,
    )
    .await;
    sync_first_watch(DESTINATION, &[Selection::History], false).await;
}

#[tokio::test]
async fn progress_preserves_the_first_play_even_when_a_sibling_already_added_the_show() {
    sync_first_watch(DESTINATION, &[Selection::Progress], false).await;
    sync_first_watch(DESTINATION, &[Selection::Progress], true).await;
}

#[tokio::test]
async fn a_policy_without_review_adds_entries_and_plays_on_its_own() {
    let (dir, db) = catalog::seeded_database().await;
    let gateway = FirstWatch {
        limited: DESTINATION,
        single_view: false,
        written: AtomicBool::new(false),
    };
    let service = sync::open(&db, dir.path(), Arc::new(gateway)).await;
    sync::scan(&service.catalog, [SOURCE, DESTINATION]).await;
    let mut draft = policy(true);
    draft.request.rules.create_entries = true;
    let policy = service.save_policy(OWNER_ID, None, draft).await.unwrap();
    let run = service
        .start(OWNER_ID, policy.id, false)
        .await
        .unwrap()
        .run
        .id;
    assert!(service.plan_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(result.run.status, RunStatus::Completed);
    assert_eq!(result.writes[0].document.operation, Operation::Create);
    assert_eq!(result.writes[0].status, WriteStatus::Applied);
}

async fn sync_first_watch(limited: Uuid, selections: &[Selection], single_view: bool) {
    let (dir, db) = catalog::seeded_database().await;
    let service = sync::open(
        &db,
        dir.path(),
        Arc::new(FirstWatch {
            limited,
            single_view,
            written: AtomicBool::new(false),
        }),
    )
    .await;
    service.catalog.store.schedule_scans().await.unwrap();
    for _ in 0..2 {
        assert!(service.catalog.scan_next().await.unwrap());
    }
    let mut draft = policy(true);
    draft.review = true;
    if !selections.contains(&Selection::Progress) {
        draft.request.selections.clear();
    }
    if selections.contains(&Selection::History) {
        draft.request.selections.push(Selected {
            data: Selection::History,
            resolver: Resolver::Merge,
        });
    }
    draft.request.rules.create_entries = true;
    let policy = service.save_policy(OWNER_ID, None, draft).await.unwrap();
    let run = service
        .start(OWNER_ID, policy.id, false)
        .await
        .unwrap()
        .run
        .id;
    assert!(service.plan_next().await.unwrap());
    let preview = service.store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(preview.writes.len(), 1);
    assert_eq!(preview.writes[0].status, WriteStatus::Review);
    service
        .store
        .review(
            OWNER_ID,
            run,
            preview.run.review_token,
            None,
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(
        result.writes[0].status,
        WriteStatus::Applied,
        "{:?}",
        result.writes[0].error
    );
    let next = service
        .start(OWNER_ID, policy.id, true)
        .await
        .unwrap()
        .run
        .id;
    assert!(service.plan_next().await.unwrap());
    assert!(
        service
            .store
            .run(OWNER_ID, next)
            .await
            .unwrap()
            .writes
            .is_empty()
    );

    let undo = async |include_removals| {
        let request = RecoveryRequest {
            target: RecoveryTarget::Run { id: run },
            protection: Protection::None,
            include_removals,
        };
        let store = &service.store;
        let undo = store.queue_recovery(OWNER_ID, request).await.unwrap();
        assert!(service.plan_next().await.unwrap());
        let mut undo = store.run(OWNER_ID, undo.run.id).await.unwrap();
        assert_eq!(undo.writes.len(), 1, "{:?}", undo.writes);
        store.cancel(OWNER_ID, undo.run.id).await.unwrap();
        undo.writes.remove(0).document
    };
    let unwatched = undo(false).await;
    assert_eq!(unwatched.operation, Operation::Update);
    assert_eq!(unwatched.fields[0].value, Some(ItemValue::Flag(false)));

    if single_view {
        // The next scan finds the series that the first play added.
        let catalog = &service.catalog.store;
        let target = catalog.target(DESTINATION).await.unwrap();
        catalog.record(&target, &series()).await.unwrap();
        let removed = undo(true).await;
        assert_eq!(removed.operation, Operation::Remove);
        assert_eq!(removed.item_key, "series");
    }
}
