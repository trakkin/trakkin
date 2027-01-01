use std::sync::atomic::AtomicBool;

use trakkin::{
    adapters::provider::library::Events,
    models::{
        catalog::{Event, EventKind, Moment},
        sync::{Protection, RecoveryRequest, RecoveryTarget},
    },
};

use super::*;

const FIRST: i64 = 1_700_000_000_000;

/// A movie that was played twice, where one library only keeps first plays.
struct FirstPlay {
    limited: Uuid,
    /// The source only knows that and when the movie was played, and the movie belongs to a series.
    single_view: bool,
    written: AtomicBool,
}

fn series() -> Item {
    Item {
        key: "series".into(),
        title: "Series".into(),
        capability_profile: "series".into(),
        addresses: vec![ContentAddress::reference("example.movies://series/1")],
        state: Some(State {
            revision: Some("added".into()),
            ..tracked(Vec::new())
        }),
        ..Default::default()
    }
}

impl FirstPlay {
    fn new(limited: Uuid, single_view: bool) -> Self {
        Self {
            limited,
            single_view,
            written: AtomicBool::new(false),
        }
    }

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
impl Gateway for FirstPlay {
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
                    references: Vec::new(),
                    progress: None,
                })
                .collect(),
            cursor: None,
            replay_cursor: None,
            deleted_ids: Vec::new(),
        })
    }

    async fn describe(&self, target: &SourceTarget) -> Result<Profile, Error> {
        let writable = target.id == DESTINATION;
        let effect = WriteEffect {
            affects: [Selection::Progress].into(),
            description: "Marks watched".into(),
        };
        Ok(Profile {
            list_events: !writable,
            write_events: writable,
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
                    creatable: writable,
                    removable: writable,
                    ..capabilities("series", Vec::new())
                },
                CapabilityProfile {
                    creatable: writable && self.limited == DESTINATION,
                    append_history: writable,
                    ..capabilities("movie", vec![capability(Field::Completed, writable)])
                },
            ],
            write_effects: [(Selection::History, effect)].into(),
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

async fn sync_first_play(gateway: FirstPlay, selections: &[Selection]) {
    let single_view = gateway.single_view;
    let harness = Harness::open(gateway).await;
    let store = &harness.service.store;
    harness.scan().await;
    let mut draft = policy(true);
    draft.review = true;
    draft.request.rules.create_entries = true;
    let resolver = |selection| match selection {
        Selection::History => Resolver::Merge,
        _ => Resolver::Union,
    };
    let selections = selections.iter().copied();
    draft.request.selections = selections
        .map(|selection| selected(selection, resolver(selection)))
        .collect();
    let policy = harness.save(draft).await;
    let run = harness.plan(&policy, false).await;
    assert_eq!(run.writes.len(), 1);
    assert_eq!(run.writes[0].status, WriteStatus::Review);
    harness.approve(&run).await.unwrap();
    let result = harness.deliver(&run).await;
    let write = &result.writes[0];
    assert_eq!(write.status, WriteStatus::Applied, "{:?}", write.error);
    let next = harness.plan(&policy, true).await;
    assert!(next.writes.is_empty());

    let undo = async |include_removals| {
        let request = RecoveryRequest {
            target: RecoveryTarget::Run { id: run.run.id },
            protection: Protection::None,
            include_removals,
        };
        let undo = store.queue_recovery(OWNER_ID, request).await.unwrap();
        assert!(harness.service.plan_next().await.unwrap());
        let mut undo = harness.run(undo.run.id).await;
        assert_eq!(undo.writes.len(), 1, "{:?}", undo.writes);
        store.cancel(OWNER_ID, undo.run.id).await.unwrap();
        undo.writes.remove(0).document
    };
    let unwatched = undo(false).await;
    assert_eq!(unwatched.operation, Operation::Update);
    assert_eq!(unwatched.fields[0].value, Some(ItemValue::Flag(false)));

    if single_view {
        // The next scan finds the series that the first play added.
        harness.record(DESTINATION, &series()).await;
        let removed = undo(true).await;
        assert_eq!(removed.operation, Operation::Remove);
        assert_eq!(removed.item_key, "series");
    }
}

#[tokio::test]
async fn a_library_that_keeps_first_plays_sends_and_receives_only_the_first_one() {
    for limited in [SOURCE, DESTINATION] {
        let selections = [Selection::Progress, Selection::History];
        sync_first_play(FirstPlay::new(limited, false), &selections).await;
    }
}

#[tokio::test]
async fn progress_keeps_the_time_of_the_first_play_when_it_also_adds_the_series() {
    let gateway = FirstPlay::new(DESTINATION, true);
    sync_first_play(gateway, &[Selection::Progress]).await;
}

#[tokio::test]
async fn a_policy_without_review_adds_entries_and_plays_on_its_own() {
    let harness = Harness::open(FirstPlay::new(DESTINATION, false)).await;
    harness.scan().await;
    let mut draft = policy(true);
    draft.request.rules.create_entries = true;
    let policy = harness.save(draft).await;
    let run = harness.plan(&policy, false).await;
    let result = harness.deliver(&run).await;
    assert_eq!(result.run.status, RunStatus::Completed);
    assert_eq!(result.writes[0].document.operation, Operation::Create);
    assert_eq!(result.writes[0].status, WriteStatus::Applied);
}
