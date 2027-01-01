mod addresses;
mod aliases;
mod checkpoints;
mod delivery;
mod episodes;
mod fallback;
mod first_plays;
mod history;
mod recovery;
mod review;
mod scans;
mod scheduling;
mod stale;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use trakkin::{
    adapters::provider::library::{
        Callback, ChangeSignal, Gateway, GatewayError as Error, ItemPage, ItemResult,
        LibraryTarget, Lookup, Write, WriteOutcome,
    },
    models::{
        auth::ADMIN_ID,
        catalog::{
            CapabilityProfile, ContentAddress, Extent, Field, FieldProfile, FieldValue, Item,
            ItemValue, ListProfile, MutationContract, Profile, State, Status, WriteEffect,
        },
        sync::{AttemptAction, Operation, ReviewDecision},
    },
    services::sync::{
        Channel, Edit, FindingKind, MembershipRoute, Policy, PolicyDraft, Resolver, Route, Rules,
        SyncService,
    },
    storage::{
        activity::{ActivityStore, TimelineFilter},
        catalog::{CatalogStore, ScanStatus},
        sync::{LockMode, RunDetail, RunStatus, RunTrigger, SyncError as StoreError, WriteStatus},
    },
};
use trakkin_provider_sdk::{
    ClientError,
    library::{Failure, FailureKind},
};
use uuid::Uuid;

use crate::support::{
    builders::{capabilities, capability, route, selected, tracked, value},
    catalog::{self, DESTINATION, SOURCE},
    database::TestDatabase,
    mappings, providers, sync,
};

const SECOND_SOURCE: Uuid = Uuid::from_u128(23);
const SECOND_DESTINATION: Uuid = Uuid::from_u128(43);

/// Two libraries with the same four shows, all watched up to episode 5 in `SOURCE`.
#[derive(Default)]
struct Fixture {
    progress: Mutex<BTreeMap<(Uuid, String), u32>>,
    received_batches: Mutex<Vec<Vec<String>>>,
    reads: Mutex<Vec<Vec<String>>>,
    rate_limit: Mutex<Option<Duration>>,
    scan_gap: Mutex<bool>,
    omit: Mutex<bool>,
    partial: Mutex<bool>,
    removals: Mutex<bool>,
    untracked: Mutex<BTreeSet<(Uuid, String)>>,
    drift: Mutex<bool>,
    unavailable: Mutex<bool>,
    reassigned: Mutex<Option<String>>,
    descriptions: AtomicUsize,
    lookups: Mutex<Vec<String>>,
}

/// The sync service on a database with two connected libraries.
struct Harness<G = Fixture> {
    database: TestDatabase,
    gateway: Arc<G>,
    service: SyncService,
}

impl Fixture {
    fn progress(&self, library: Uuid, key: &str) -> u32 {
        let progress = self.progress.lock().unwrap();
        progress
            .get(&(library, key.into()))
            .copied()
            .unwrap_or_default()
    }

    fn set_progress<'a>(&self, keys: impl IntoIterator<Item = &'a str>, count: u32) {
        let keys = keys.into_iter().map(|key| (DESTINATION, key.into()));
        let mut progress = self.progress.lock().unwrap();
        progress.extend(keys.map(|key| (key, count)));
    }

    fn batches(&self) -> Vec<Vec<String>> {
        self.received_batches.lock().unwrap().clone()
    }

    fn descriptions(&self) -> usize {
        self.descriptions.load(Ordering::Relaxed)
    }
}

#[tonic::async_trait]
impl Gateway for Fixture {
    async fn callback(
        &self,
        target: &LibraryTarget,
        _: Callback,
    ) -> Result<(u16, Vec<ChangeSignal>), Error> {
        let signal = ChangeSignal {
            namespace: target.namespace.clone(),
            key: target.key.clone(),
            items: vec!["30".into()],
            events: Vec::new(),
            rescan: false,
        };
        Ok((204, vec![signal]))
    }

    async fn list_items(
        &self,
        target: &LibraryTarget,
        _: Option<String>,
        _: u32,
    ) -> Result<ItemPage, Error> {
        if let Some(delay) = self.rate_limit.lock().unwrap().take() {
            let failure = Failure::new(FailureKind::RateLimited, "Fixture is rate limited");
            return Err(ClientError::from(failure.with_retry_after(delay)).into());
        }
        let gap = target.id == DESTINATION && *self.scan_gap.lock().unwrap();
        let items = ["10", "20", "30", "40"]
            .into_iter()
            .filter(|key| !gap || *key == "10")
            .map(|key| match target.id {
                SOURCE => item(key, 5),
                library => item(key, self.progress(library, key)),
            })
            .collect();
        Ok(ItemPage {
            items,
            cursor: None,
            complete: true,
        })
    }

    async fn get_items(
        &self,
        target: &LibraryTarget,
        mut keys: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        assert!(target.id == DESTINATION || *self.removals.lock().unwrap());
        keys.sort();
        self.reads.lock().unwrap().push(keys.clone());
        let gap = *self.scan_gap.lock().unwrap();
        Ok(keys
            .into_iter()
            .filter(|key| !*self.omit.lock().unwrap() || key != "20")
            .map(|key| {
                let result = match (gap, key.as_str()) {
                    (true, "20") => ItemResult::Absent,
                    (true, "30") => ItemResult::Unavailable(Failure::unsupported()),
                    _ => {
                        let mut current = item(&key, self.progress(target.id, &key));
                        let untracked = self.untracked.lock().unwrap();
                        current.state.as_mut().unwrap().tracked =
                            !untracked.contains(&(target.id, key.clone()));
                        if self.reassigned.lock().unwrap().as_ref() == Some(&key) {
                            current.addresses = vec![ContentAddress::reference(
                                "example.tracker://media/replacement",
                            )];
                        }
                        ItemResult::Found(Box::new(current))
                    }
                };
                (key, result)
            })
            .collect())
    }

    async fn describe(&self, target: &LibraryTarget) -> Result<Profile, Error> {
        self.descriptions.fetch_add(1, Ordering::Relaxed);
        if target.id == SOURCE && *self.unavailable.lock().unwrap() {
            return Err(Error::Admission("input offline".into()));
        }
        let removable = *self.removals.lock().unwrap();
        let drift = self.drift.lock().unwrap().then(|| {
            let effect = WriteEffect {
                affects: [Channel::Status].into(),
                description: String::new(),
            };
            (Channel::Progress, effect)
        });
        let list = FieldProfile {
            list: Some(ListProfile {
                label: "Queue".into(),
                semantic: None,
                removable: target.id == DESTINATION,
                auto_consumed: false,
            }),
            ..capability(list(target.id), target.id == DESTINATION)
        };
        let note = FieldProfile {
            clearable: true,
            note_limit: Some(12),
            ..capability(Field::Note, true)
        };
        let status = capability(Field::Status, true);
        let fields = vec![list, note, status, capability(progress(), true)];
        Ok(Profile {
            identity_namespaces: ["example.tracker".into()].into(),
            maximum_writes: 2,
            mutation: removable.then_some(MutationContract {
                checks_revision: true,
                atomic: true,
                deduplicates_operations: false,
            }),
            write_effects: drift.into_iter().collect(),
            capability_profiles: vec![CapabilityProfile {
                removable,
                creatable: removable,
                ..capabilities("anime", fields)
            }],
            ..Default::default()
        })
    }

    async fn lookup(&self, _: &LibraryTarget, keys: Vec<String>) -> Result<Vec<Lookup>, Error> {
        self.lookups.lock().unwrap().extend(keys);
        Ok(Vec::new())
    }

    async fn write_batch(
        &self,
        target: &LibraryTarget,
        writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        assert!(matches!(target.id, DESTINATION | SECOND_DESTINATION));
        assert!((1..=2).contains(&writes.len()));
        for write in &writes {
            let count = self.progress(target.id, &write.item);
            assert_eq!(write.expected_revision, Some(format!("rev-{count}")));
        }
        let mut batches = self.received_batches.lock().unwrap();
        batches.push(writes.iter().map(|write| write.item.clone()).collect());
        let mut progress = self.progress.lock().unwrap();
        if batches.len() == 1 && !*self.removals.lock().unwrap() {
            let key = &writes[0].item;
            progress.insert((target.id, key.clone()), 5);
            if *self.partial.lock().unwrap() {
                let applied = WriteOutcome::Applied(Box::new(item(key, 5)));
                return Ok([(key.clone(), applied)].into());
            }
            return Err(Error::Invalid(
                "Fixture lost the response after its first item",
            ));
        }
        Ok(writes
            .into_iter()
            .map(|write| {
                let mut fields = write.fields.iter();
                let count = fields.find_map(|field| match field.value {
                    Some(ItemValue::Count(count)) => Some(count),
                    _ => None,
                });
                let count = count.unwrap_or_default();
                let key = (target.id, write.item.clone());
                progress.insert(key.clone(), count);
                let mut observed = item(&write.item, count);
                let mut untracked = self.untracked.lock().unwrap();
                if write.operation == Operation::Remove {
                    untracked.insert(key);
                    observed.state.as_mut().unwrap().tracked = false;
                } else {
                    untracked.remove(&key);
                }
                (write.item, WriteOutcome::Applied(Box::new(observed)))
            })
            .collect())
    }
}

impl Harness {
    async fn start() -> Self {
        Self::open(Fixture::default()).await
    }

    async fn scanned() -> Self {
        let harness = Self::start().await;
        harness.scan().await;
        harness
    }
}

impl<G: Gateway + 'static> Harness<G> {
    async fn open(gateway: G) -> Self {
        let database = catalog::seeded_database().await;
        let gateway = Arc::new(gateway);
        Self {
            service: sync::open(&database.pool, database.path(), gateway.clone()).await,
            database,
            gateway,
        }
    }

    async fn scan(&self) {
        sync::scan(&self.service.catalog, [SOURCE, DESTINATION]).await;
    }

    /// Stores an item as if the library had just reported it.
    async fn record(&self, library: Uuid, item: &Item) {
        let store = &self.service.catalog.store;
        let target = store.target(library).await.unwrap();
        store.record(&target, item).await.unwrap();
    }

    async fn save(&self, draft: PolicyDraft) -> Policy {
        let saved = self.service.save_policy(ADMIN_ID, None, draft).await;
        saved.unwrap()
    }

    async fn plan(&self, policy: &Policy, preview: bool) -> RunDetail {
        let started = self
            .service
            .start(ADMIN_ID, policy.id, preview)
            .await
            .unwrap();
        assert!(self.service.plan_next().await.unwrap());
        self.run(started.run.id).await
    }

    async fn run(&self, id: Uuid) -> RunDetail {
        self.service.store.run(ADMIN_ID, id).await.unwrap()
    }

    async fn review(
        &self,
        run: &RunDetail,
        writes: Option<&[Uuid]>,
        decision: ReviewDecision,
    ) -> Result<RunDetail, StoreError> {
        let (store, token) = (&self.service.store, run.run.review_token);
        store
            .review(ADMIN_ID, run.run.id, token, writes, decision)
            .await
    }

    async fn approve(&self, run: &RunDetail) -> Result<RunDetail, StoreError> {
        self.review(run, None, ReviewDecision::Approve).await
    }

    /// Sends everything that is queued and returns the run.
    async fn deliver(&self, run: &RunDetail) -> RunDetail {
        while self.service.execute_next().await.unwrap() {}
        self.run(run.run.id).await
    }

    async fn execute(&self, statement: &'static str) {
        sqlx::raw_sql(statement)
            .execute(&self.database.pool)
            .await
            .unwrap();
    }
}

fn policy(enabled: bool) -> PolicyDraft {
    PolicyDraft {
        name: "Queue fixture".into(),
        enabled,
        review: false,
        route: Route {
            rules: Rules {
                create_entries: false,
                derive_status: false,
                ..Default::default()
            },
            ..route([SOURCE], [DESTINATION])
        },
    }
}

fn item(key: &str, count: u32) -> Item {
    let reference = format!("example.tracker://media/{key}");
    Item {
        key: key.into(),
        capability_profile: "anime".into(),
        title: format!("Anime {key}"),
        addresses: vec![
            ContentAddress::reference(&reference),
            ContentAddress::counter(&reference, "episode", "episode"),
        ],
        // A show that is still airing has no total. Services report the progress as what they know.
        extents: vec![Extent {
            axis: "episode".into(),
            count,
            complete: false,
        }],
        state: Some(State {
            revision: Some(format!("rev-{count}")),
            ..tracked(vec![value(progress(), ItemValue::Count(count))])
        }),
        ..Default::default()
    }
}

fn list(library: Uuid) -> Field {
    let list = if library == SOURCE {
        "planned"
    } else {
        "weekend"
    };
    Field::Membership { list: list.into() }
}

fn progress() -> Field {
    Field::Progress {
        axis: "episode".into(),
    }
}

fn count(run: &RunDetail, status: WriteStatus) -> usize {
    let writes = run.writes.iter();
    writes.filter(|write| write.status == status).count()
}
