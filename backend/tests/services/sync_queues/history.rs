use std::sync::atomic::{AtomicBool, Ordering};

use trakkin::{
    adapters::provider::library::Events,
    models::{
        catalog::{Event, EventKind, Moment, WriteEffect},
        sync::Operation,
    },
};

use super::*;

struct FirstWatch {
    limited: Uuid,
    written: AtomicBool,
}

const FIRST: i64 = 1_700_000_000_000;

fn movie(tracked: bool, watched: bool) -> Item {
    Item {
        key: "movie".into(),
        title: "Movie".into(),
        capability_profile: "movie".into(),
        addresses: vec![ContentAddress::reference("example.movies://movie/7")],
        state: Some(State {
            tracked,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Some(ItemValue::Flag(watched)),
                changed_at: None,
            }],
            revision: None,
        }),
        ..Default::default()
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
                vec![movie(true, true)]
            } else if self.limited == SOURCE {
                vec![movie(true, false)]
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
                .map(|time| Event {
                    id: Some(time.to_string()),
                    item: Some("movie".into()),
                    kind: EventKind::Completed,
                    time: Moment::Instant(time),
                    references: vec![],
                    progress: None,
                })
                .into(),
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
            capability_profiles: vec![CapabilityProfile {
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
            }],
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
                outcome: Ok(vec![movie(false, false)]),
            })
            .collect())
    }

    async fn get_items(
        &self,
        _: &SourceTarget,
        _: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        let watched = self.written.load(Ordering::SeqCst);
        Ok(BTreeMap::from([(
            "movie".into(),
            ItemResult::Found(Box::new(movie(self.limited == SOURCE || watched, watched))),
        )]))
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
            if self.limited == SOURCE {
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
                result: Ok(Box::new(movie(true, true))),
            },
        )]))
    }
}

#[tokio::test]
async fn first_watch_takes_precedence_over_progress_in_either_direction() {
    sync_first_watch(SOURCE, true).await;
    sync_first_watch(DESTINATION, true).await;
    sync_first_watch(DESTINATION, false).await;
}

async fn sync_first_watch(limited: Uuid, progress: bool) {
    let (dir, db) = catalog::seeded_database().await;
    let service = sync::open(
        &db,
        dir.path(),
        Arc::new(FirstWatch {
            limited,
            written: AtomicBool::new(false),
        }),
    )
    .await;
    service.catalog.store.schedule_scans().await.unwrap();
    for _ in 0..2 {
        assert!(service.catalog.scan_next().await.unwrap());
    }
    let mut draft = policy(true);
    if !progress {
        draft.request.selections.clear();
    }
    draft.request.selections.push(Selected {
        data: Selection::History,
        resolver: Resolver::Merge,
    });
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
}
