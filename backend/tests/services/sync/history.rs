use trakkin::{
    adapters::provider::library::Events,
    models::catalog::{Event, EventKind, Moment},
    storage::catalog::Scan,
};

use super::*;

const NATIVE: &str = "community:123";

/// Two libraries with a lecture that was played once in `SOURCE`.
#[derive(Default)]
struct Archive {
    /// The reply to a new play contains its ID but not whether its time was saved.
    receipt: bool,
    received: AtomicUsize,
    /// The play that `DESTINATION` lists.
    observed: Mutex<Option<&'static str>>,
    unidentified: Mutex<bool>,
    stuck: Mutex<bool>,
}

fn lecture() -> Item {
    Item {
        key: "lecture".into(),
        capability_profile: "lecture".into(),
        title: "Fixture lecture".into(),
        addresses: vec![ContentAddress::reference(
            "archive.private://collection/lecture-123",
        )],
        state: Some(tracked(Vec::new())),
        ..Default::default()
    }
}

#[tonic::async_trait]
impl Gateway for Archive {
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
        if *self.unidentified.lock().unwrap() {
            observed.addresses.clear();
        }
        let observed = ItemResult::Found(Box::new(observed));
        Ok([("lecture".into(), observed)].into())
    }

    async fn lookup(&self, _: &SourceTarget, _: Vec<String>) -> Result<Vec<Lookup>, Error> {
        Ok(Vec::new())
    }

    async fn describe(&self, target: &SourceTarget) -> Result<Profile, Error> {
        Ok(Profile {
            identity_namespaces: ["archive.private".into()].into(),
            list_events: true,
            write_events: target.id == DESTINATION,
            capability_profiles: vec![CapabilityProfile {
                append_history: true,
                ..capabilities("lecture", Vec::new())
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
    ) -> Result<Events, Error> {
        let id = if target.id == SOURCE {
            Some("play-at-origin")
        } else {
            *self.observed.lock().unwrap()
        };
        let events = id.map(|id| Event {
            id: Some(id.into()),
            item: Some("lecture".into()),
            references: lecture().references().map(String::from).collect(),
            kind: EventKind::Completed,
            time: Moment::Instant(1_700_000_000_000),
            progress: None,
        });
        let stuck = *self.stuck.lock().unwrap();
        Ok(Events {
            events: events.into_iter().collect(),
            cursor: stuck.then(|| "private-token".into()),
            replay_cursor: None,
            deleted_ids: Vec::new(),
        })
    }

    async fn write_batch(
        &self,
        target: &SourceTarget,
        writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        let [write] = writes.as_slice() else {
            panic!("expected one write")
        };
        assert_eq!(target.id, DESTINATION);
        assert!(write.fields.is_empty());
        assert!(write.event.as_ref().unwrap().id.is_some());
        self.received.fetch_add(1, Ordering::Relaxed);
        let outcome = if self.receipt {
            WriteOutcome::History {
                native_id: NATIVE.into(),
                result: Err("backdate interrupted".into()),
            }
        } else {
            WriteOutcome::Uncertain("community response was lost".into())
        };
        Ok([(write.item.clone(), outcome)].into())
    }
}

impl Archive {
    fn received(&self) -> usize {
        self.received.load(Ordering::Relaxed)
    }
}

async fn archive(receipt: bool) -> (Harness<Archive>, Policy) {
    let harness = Harness::open(Archive {
        receipt,
        ..Default::default()
    })
    .await;
    harness.scan().await;
    let policy = PolicyDraft {
        name: "Merge watch history".into(),
        enabled: true,
        review: true,
        request: PreviewRequest {
            selections: vec![selected(Selection::History, Resolver::Merge)],
            ..request([SOURCE], [DESTINATION])
        },
    };
    let policy = harness.save(policy).await;
    (harness, policy)
}

async fn plays(harness: &Harness<Archive>, library: Uuid) -> Vec<Option<String>> {
    let store = &harness.service.catalog.store;
    let page = store.events(ADMIN_ID, library, "lecture", None).await;
    let events = page.unwrap().events.into_iter();
    events.map(|play| play.event.id).collect()
}

async fn send(harness: &Harness<Archive>, policy: &Policy, preview: bool) -> RunDetail {
    let run = harness.plan(policy, preview).await;
    assert_eq!(run.writes.len(), 1);
    assert_eq!(run.writes[0].status, WriteStatus::Review);
    assert!(!harness.service.execute_next().await.unwrap());
    harness.approve(&run).await.unwrap();
    let result = harness.deliver(&run).await;
    assert_eq!(result.writes[0].status, WriteStatus::Uncertain);
    assert_eq!(harness.gateway.received(), 1);
    result
}

#[tokio::test]
async fn a_play_is_imported_once_and_not_sent_again_after_a_lost_reply() {
    let (harness, policy) = archive(false).await;
    harness.scan().await;
    assert_eq!(plays(&harness, SOURCE).await.len(), 1);
    for preview in [false, true] {
        send(&harness, &policy, preview).await;
    }
}

#[tokio::test]
async fn a_half_added_play_is_confirmed_by_its_native_id_and_imported_once() {
    let (harness, policy) = archive(true).await;
    let run = send(&harness, &policy, false).await;
    let write = &run.writes[0];
    let error = write.error.as_deref().unwrap();
    assert!(error.contains("The play may still show the date it was added."));
    for (observed, unidentified, status) in [
        ("community:stranger", false, WriteStatus::Uncertain),
        (NATIVE, true, WriteStatus::Uncertain),
        (NATIVE, false, WriteStatus::Applied),
    ] {
        *harness.gateway.observed.lock().unwrap() = Some(observed);
        *harness.gateway.unidentified.lock().unwrap() = unidentified;
        let (store, action) = (&harness.service.store, AttemptAction::CheckAgain);
        let check = store.resolve_attempt(ADMIN_ID, run.run.id, write.id, 1, action);
        check.await.unwrap();
        let checked = harness.deliver(&run).await;
        assert_eq!(checked.writes[0].status, status);
        if status == WriteStatus::Applied {
            let resolution = checked.writes[0].resolution.as_deref().unwrap();
            assert!(resolution.contains(NATIVE));
            assert_eq!(checked.run.status, RunStatus::Completed);
        }
    }
    sync::scan(&harness.service.catalog, [DESTINATION]).await;
    assert_eq!(plays(&harness, DESTINATION).await, [Some(NATIVE.into())]);
    let receipts = sqlx::query_scalar::<_, String>(
        "SELECT native_event_id FROM sync_event_dispatches WHERE write_id = $1",
    )
    .bind(write.id)
    .fetch_all(&harness.database.pool)
    .await
    .unwrap();
    assert_eq!(receipts, [NATIVE]);
    assert_eq!(harness.gateway.received(), 1);
}

#[tokio::test]
async fn a_failed_or_stuck_history_import_is_reported_and_imports_nothing_twice() {
    let harness = Harness::open(Archive::default()).await;
    let pool = &harness.database.pool;
    let store = &harness.service.catalog.store;
    let refresh = async || -> Scan {
        sync::scan(&harness.service.catalog, [SOURCE]).await;
        store.latest(ADMIN_ID, SOURCE).await.unwrap().unwrap()
    };
    let mut guard = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE catalog_event_cursors IN SHARE MODE")
        .execute(&mut *guard)
        .await
        .unwrap();
    let cancel = async {
        let waiting = r#"
SELECT pg_cancel_backend(pid) FROM pg_locks
JOIN pg_database ON pg_database.oid = database
WHERE
    datname = current_database()
    AND relation = 'catalog_event_cursors'::regclass
    AND NOT granted
"#;
        let cancelled = || sqlx::query_scalar::<_, bool>(waiting).fetch_optional(pool);
        while cancelled().await.unwrap() != Some(true) {
            tokio::task::yield_now().await;
        }
    };
    let failed = async { tokio::join!(refresh(), cancel).0 };
    let failed = tokio::time::timeout(Duration::from_secs(10), failed).await;
    let failed = failed.unwrap();
    guard.rollback().await.unwrap();
    assert_eq!(failed.status, ScanStatus::Complete);
    assert!(failed.history_error.is_some());
    assert!(plays(&harness, SOURCE).await.is_empty());

    *harness.gateway.stuck.lock().unwrap() = true;
    let stuck = refresh().await;
    assert_eq!(stuck.history_pending, Some(true));
    assert!(stuck.history_through.is_none());
    let error = stuck.history_error.unwrap();
    assert!(error.contains("cursor"));
    assert!(!error.contains("private-token"));

    *harness.gateway.stuck.lock().unwrap() = false;
    let recovered = refresh().await;
    assert!(recovered.history_error.is_none());
    assert_eq!(recovered.history_pending, Some(false));
    assert_eq!(recovered.history_through, Some(1_700_000_000_000));
    assert_eq!(plays(&harness, SOURCE).await.len(), 1);
}
