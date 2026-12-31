mod aliases;
mod catalog_scale;
mod checkpoints;
mod delivery;
mod episodes;
mod fallback;
mod history;
mod recovery;
mod review;
mod scans;
mod scheduling;
mod stale;

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use trakkin::{
    adapters::provider::library::{
        Error, Gateway, ItemPage, ItemResult, Lookup, SourceTarget, Write, WriteOutcome,
    },
    models::{
        auth::OWNER_ID,
        catalog::{
            CapabilityProfile, ContentAddress, Field, FieldProfile, FieldValue, Item, ItemValue,
            ListProfile, Profile, State,
        },
        schedule::Schedule,
        sync::{AttemptAction, ReviewDecision},
    },
    services::{
        catalog::CatalogService,
        sync::{
            Edit, FindingKind, MembershipRoute, Policy, PolicyDraft, PreviewRequest,
            ProgressCounting, Resolver, Rules, Selected, Selection, SyncService,
        },
    },
    storage::{
        activity::{ActivityStore, TimelineFilter},
        catalog::{CatalogStore, ScanStatus},
        connections::{ConnectionMasterKey, PostgresConnectionRepository},
        database::DatabaseRuntime,
        mappings::MappingStore,
        sync::{RunStatus, RunTrigger, SyncStore, WriteStatus},
    },
};
use trakkin_fixtures::git::GitServer;
use trakkin_provider_sdk::library::{ClientError, Failure, FailureKind};
use uuid::Uuid;

use crate::support::{catalog, mappings, sync};

const SOURCE: Uuid = catalog::SOURCE;
const DESTINATION: Uuid = catalog::DESTINATION;
const SECOND_DESTINATION: Uuid = Uuid::from_u128(43);
const ALIAS: Uuid = Uuid::from_u128(23);

#[derive(Default)]
struct Fixture {
    progress: Mutex<BTreeMap<String, u32>>,
    second_progress: Mutex<BTreeMap<String, u32>>,
    received_batches: Mutex<Vec<Vec<String>>>,
    reads: Mutex<Vec<Vec<String>>>,
    rate_limit: Mutex<Option<Duration>>,
    scan_gap: Mutex<bool>,
    omit: Mutex<bool>,
    partial: Mutex<bool>,
    removals: Mutex<bool>,
    untracked: Mutex<std::collections::BTreeSet<(Uuid, String)>>,
    drift: Mutex<bool>,
    unavailable: Mutex<bool>,
    reassigned: Mutex<Option<String>>,
    descriptions: std::sync::atomic::AtomicUsize,
    lookups: Mutex<Vec<String>>,
}

struct Harness {
    _directory: tempfile::TempDir,
    database: DatabaseRuntime,
    gateway: Arc<Fixture>,
    service: SyncService,
}

impl Fixture {
    fn progress_for(&self, source: Uuid) -> &Mutex<BTreeMap<String, u32>> {
        if source == SECOND_DESTINATION {
            &self.second_progress
        } else {
            &self.progress
        }
    }
}

#[tonic::async_trait]
impl Gateway for Fixture {
    async fn callback(
        &self,
        target: &SourceTarget,
        _: trakkin::adapters::provider::library::Callback,
    ) -> Result<(u16, Vec<trakkin::adapters::provider::library::ChangeSignal>), Error> {
        Ok((
            204,
            vec![trakkin::adapters::provider::library::ChangeSignal {
                namespace: target.namespace.clone(),
                key: target.key.clone(),
                items: vec!["30".into()],
                events: vec![],
                rescan: false,
            }],
        ))
    }

    async fn list_items(
        &self,
        target: &SourceTarget,
        _: Option<String>,
        _: u32,
    ) -> Result<ItemPage, Error> {
        if let Some(delay) = self.rate_limit.lock().unwrap().take() {
            let failure = Failure::new(FailureKind::RateLimited, "Fixture is rate limited");
            return Err(ClientError::from(failure.with_retry_after(delay)).into());
        }
        let progress = self.progress_for(target.id).lock().unwrap();
        let gap = target.id == DESTINATION && *self.scan_gap.lock().unwrap();
        let items = ["10", "20", "30", "40"]
            .into_iter()
            .filter(|key| !gap || *key == "10")
            .map(|key| {
                item(
                    key,
                    if target.id == SOURCE {
                        5
                    } else {
                        progress.get(key).copied().unwrap_or(0)
                    },
                )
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
        target: &SourceTarget,
        mut keys: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        assert!(target.id == DESTINATION || *self.removals.lock().unwrap());
        keys.sort();
        self.reads.lock().unwrap().push(keys.clone());
        let progress = self.progress_for(target.id).lock().unwrap();
        let gap = *self.scan_gap.lock().unwrap();
        Ok(keys
            .into_iter()
            .filter(|key| !*self.omit.lock().unwrap() || key != "20")
            .map(|key| {
                let result = match (gap, key.as_str()) {
                    (true, "20") => ItemResult::Absent,
                    (true, "30") => ItemResult::Unavailable(
                        trakkin_provider_sdk::library::Failure::unsupported(),
                    ),
                    _ => {
                        let mut current = item(&key, progress.get(&key).copied().unwrap_or(0));
                        if self
                            .untracked
                            .lock()
                            .unwrap()
                            .contains(&(target.id, key.clone()))
                        {
                            current.state.as_mut().unwrap().tracked = false;
                        }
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

    async fn describe(&self, target: &SourceTarget) -> Result<Profile, Error> {
        self.descriptions
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if target.id == SOURCE && *self.unavailable.lock().unwrap() {
            return Err(Error::Admission("input offline".into()));
        }
        let removable = *self.removals.lock().unwrap();
        Ok(Profile {
            identity_namespaces: ["example.tracker".into()].into(),
            maximum_writes: 2,
            mutation: removable.then_some(trakkin::models::catalog::MutationContract {
                checks_revision: true,
                atomic: true,
                deduplicates_operations: false,
            }),
            write_effects: if *self.drift.lock().unwrap() {
                BTreeMap::from([(
                    Selection::Progress,
                    trakkin::models::catalog::WriteEffect {
                        affects: [Selection::Status].into(),
                        description: String::new(),
                    },
                )])
            } else {
                BTreeMap::new()
            },
            capability_profiles: vec![CapabilityProfile {
                id: "anime".into(),
                removable,
                creatable: removable,
                append_history: false,
                fields: vec![
                    FieldProfile {
                        field: list(target.id),
                        writable: target.id == DESTINATION,
                        clearable: false,
                        list: Some(ListProfile {
                            label: "Queue".into(),
                            semantic: None,
                            removable: target.id == DESTINATION,
                            auto_consumed: false,
                        }),
                        note_limit: None,
                        scale: None,
                    },
                    FieldProfile {
                        field: Field::Note,
                        writable: true,
                        clearable: true,
                        list: None,
                        note_limit: Some(12),
                        scale: None,
                    },
                    FieldProfile {
                        field: Field::Status,
                        writable: true,
                        clearable: false,
                        list: None,
                        note_limit: None,
                        scale: None,
                    },
                    FieldProfile {
                        field: progress(),
                        writable: true,
                        clearable: false,
                        list: None,
                        note_limit: None,
                        scale: None,
                    },
                ],
            }],
            ..Default::default()
        })
    }

    async fn lookup(&self, _: &SourceTarget, keys: Vec<String>) -> Result<Vec<Lookup>, Error> {
        self.lookups.lock().unwrap().extend(keys);
        Ok(Vec::new())
    }

    async fn write_batch(
        &self,
        target: &SourceTarget,
        writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        assert!(matches!(target.id, DESTINATION | SECOND_DESTINATION));
        assert!((1..=2).contains(&writes.len()));
        for write in &writes {
            let count = self
                .progress_for(target.id)
                .lock()
                .unwrap()
                .get(&write.item)
                .copied()
                .unwrap_or_default();
            assert_eq!(write.expected_revision, Some(format!("rev-{count}")));
        }
        let mut batches = self.received_batches.lock().unwrap();
        batches.push(writes.iter().map(|write| write.item.clone()).collect());
        let mut progress = self.progress_for(target.id).lock().unwrap();
        if batches.len() == 1 && !*self.removals.lock().unwrap() {
            progress.insert(writes[0].item.clone(), 5);
            if *self.partial.lock().unwrap() {
                let key = &writes[0].item;
                return Ok(BTreeMap::from([(
                    key.clone(),
                    WriteOutcome::Applied(Box::new(item(key, 5))),
                )]));
            }
            return Err(Error::Invalid(
                "Fixture lost the response after its first item",
            ));
        }
        Ok(writes
            .into_iter()
            .map(|write| {
                let count = write
                    .fields
                    .iter()
                    .find_map(|f| match f.value {
                        Some(ItemValue::Count(n)) => Some(n),
                        _ => None,
                    })
                    .unwrap_or(0);
                progress.insert(write.item.clone(), count);
                let mut observed = item(&write.item, count);
                let mut untracked = self.untracked.lock().unwrap();
                if write.operation == trakkin::models::sync::Operation::Remove {
                    untracked.insert((target.id, write.item.clone()));
                    observed.state.as_mut().unwrap().tracked = false;
                } else {
                    untracked.remove(&(target.id, write.item.clone()));
                }
                (write.item, WriteOutcome::Applied(Box::new(observed)))
            })
            .collect())
    }
}

impl Harness {
    async fn start() -> Self {
        let (directory, database) = catalog::seeded_database().await;
        let gateway = Arc::new(Fixture::default());
        let service = sync::open(&database, directory.path(), gateway.clone()).await;
        Self {
            _directory: directory,
            database,
            gateway,
            service,
        }
    }

    async fn scanned() -> Self {
        let harness = Self::start().await;
        harness.scan().await;
        harness
    }

    async fn scan(&self) {
        sync::scan(&self.service.catalog, [SOURCE, DESTINATION]).await;
    }

    async fn save(&self, draft: PolicyDraft) -> Policy {
        self.service
            .save_policy(OWNER_ID, None, draft)
            .await
            .unwrap()
    }

    async fn plan(&self, policy: &Policy, preview: bool) -> Uuid {
        let run = self
            .service
            .start(OWNER_ID, policy.id, preview)
            .await
            .unwrap();
        assert!(self.service.plan_next().await.unwrap());
        run.run.id
    }
}

fn policy(enabled: bool) -> PolicyDraft {
    PolicyDraft {
        name: "Queue fixture".into(),
        enabled,
        review: false,
        schedule: Schedule::Manual,
        request: PreviewRequest {
            sources: vec![SOURCE],
            destinations: vec![DESTINATION],
            memberships: Vec::new(),
            progress_counting: ProgressCounting::Contiguous,
            rules: Rules {
                create_entries: false,
                derive_status: false,
                ..Default::default()
            },
            selections: vec![Selected {
                data: Selection::Progress,
                resolver: Resolver::Union,
            }],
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
        state: Some(State {
            tracked: true,
            revision: Some(format!("rev-{count}")),
            fields: vec![FieldValue {
                field: progress(),
                value: Some(ItemValue::Count(count)),
                changed_at: None,
            }],
        }),
        ..Default::default()
    }
}

fn list(id: Uuid) -> Field {
    Field::Membership {
        list: if id == SOURCE { "planned" } else { "weekend" }.into(),
    }
}

fn progress() -> Field {
    Field::Progress {
        axis: "episode".into(),
    }
}
