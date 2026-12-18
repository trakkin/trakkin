#![cfg(feature = "embedded-database")]

mod catalog_scale;
mod checkpoints;
mod episodes;
#[path = "../support/mappings.rs"]
mod mappings;
mod recovery;
mod stale;
#[path = "../support/catalog.rs"]
mod support;
#[path = "../support/sync.rs"]
mod sync;
mod wire_replies;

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

const SOURCE: Uuid = support::SOURCE;
const DESTINATION: Uuid = support::DESTINATION;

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

const SECOND_DESTINATION: Uuid = Uuid::from_u128(43);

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
        let (directory, database) = support::seeded_database().await;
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

#[tokio::test]
async fn reclaims_planning_but_fences_a_stale_lease_and_a_cancelled_plan() {
    let harness = Harness::start().await;
    let store = &harness.service.store;
    let policy = harness.save(policy(false)).await;
    let queued = harness
        .service
        .start(OWNER_ID, policy.id, true)
        .await
        .unwrap();
    assert_eq!(queued.run.status, RunStatus::Queued);
    assert!(
        harness
            .service
            .start(OWNER_ID, policy.id, false)
            .await
            .is_err()
    );
    let first = store.claim_plan().await.unwrap().unwrap();
    assert_eq!(first.id, queued.run.id);
    assert!(store.claim_plan().await.unwrap().is_none());
    sqlx::query(
        r#"
UPDATE sync_runs
SET planning_until = CURRENT_TIMESTAMP - INTERVAL '1 second'
WHERE id = $1
"#,
    )
    .bind(first.id)
    .execute(&harness.database.pool())
    .await
    .unwrap();
    let successor = store.claim_plan().await.unwrap().unwrap();
    assert_eq!(successor.id, first.id);
    store
        .finish_plan(&first, Err("Stale finding".into()))
        .await
        .unwrap();
    let current = store.run(OWNER_ID, first.id).await.unwrap();
    assert_eq!(current.run.status, RunStatus::Planning);
    assert_eq!(current.run.finding_count, 0);
    store.cancel(OWNER_ID, first.id).await.unwrap();
    store
        .finish_plan(&successor, Err("Cancelled finding".into()))
        .await
        .unwrap();
    let cancelled = store.run(OWNER_ID, successor.id).await.unwrap();
    assert_eq!(cancelled.run.status, RunStatus::Cancelled);
    assert_eq!(cancelled.run.finding_count, 0);
    assert!(
        harness
            .service
            .start(OWNER_ID, policy.id, false)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn findings_group_thousands_of_items_and_page_their_evidence() {
    let harness = Harness::start().await;
    let store = &harness.service.store;
    let draft = policy(false);
    let policy = harness.save(draft.clone()).await;
    let queued = harness
        .service
        .start(OWNER_ID, policy.id, true)
        .await
        .unwrap();
    let claim = store.claim_plan().await.unwrap().unwrap();
    let library = (1..=2051)
        .map(|key| (SOURCE, item(&key.to_string(), 1)))
        .collect::<Vec<_>>();
    let plan = trakkin::services::sync::plan(&draft.request, &library, []);
    let preview = serde_json::to_value(&plan).unwrap();
    assert_eq!(preview["findings"].as_array().unwrap().len(), 1);
    assert_eq!(preview["findings"][0]["count"], 2051);
    assert!(preview.to_string().len() < 512);
    store.finish_plan(&claim, Ok(plan)).await.unwrap();
    let run = store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_eq!(run.run.finding_count, 2051);
    assert_eq!(run.run.write_count, 0);
    let groups = store.findings(OWNER_ID, None, None).await.unwrap().groups;
    let [group] = groups.as_slice() else {
        panic!("expected one finding group")
    };
    assert_eq!(group.kind, FindingKind::NoDestinationMatch);
    assert_eq!(group.source_id, Some(SOURCE));
    assert_eq!(group.count, 2051);
    let first = store.finding_items(OWNER_ID, group.id, None).await.unwrap();
    assert_eq!(first.items.len(), 30);
    assert_eq!(first.items[0].item_key.as_deref(), Some("1"));
    assert_eq!(
        first.items[0].reference.as_deref(),
        Some("example.tracker://media/1")
    );
    let second = store
        .finding_items(OWNER_ID, group.id, first.next_cursor)
        .await
        .unwrap();
    assert_eq!(second.items[0].position, 31);
    let last = store
        .finding_items(OWNER_ID, group.id, Some(2050))
        .await
        .unwrap();
    assert_eq!(last.items[0].position, 2051);
    assert!(last.next_cursor.is_none());
    assert!(
        store
            .finding_items(Uuid::nil(), group.id, None)
            .await
            .unwrap()
            .items
            .is_empty()
    );

    harness
        .service
        .start(OWNER_ID, policy.id, true)
        .await
        .unwrap();
    assert_eq!(
        store
            .findings(OWNER_ID, None, None)
            .await
            .unwrap()
            .groups
            .len(),
        1
    );
    let claim = store.claim_plan().await.unwrap().unwrap();
    store
        .finish_plan(
            &claim,
            Ok(trakkin::services::sync::plan(&draft.request, &[], [])),
        )
        .await
        .unwrap();
    assert!(
        store
            .findings(OWNER_ID, None, None)
            .await
            .unwrap()
            .groups
            .is_empty()
    );
    assert_eq!(
        store
            .findings(OWNER_ID, Some(run.run.id), None)
            .await
            .unwrap()
            .groups
            .len(),
        1
    );
}

#[tokio::test]
async fn a_policy_with_an_impossible_timer_reports_the_expression_field() {
    let harness = Harness::start().await;
    let mut draft = policy(true);
    draft.schedule = Schedule::Cron {
        expression: "0 0 30 2 *".into(),
    };
    let error = harness
        .service
        .save_policy(OWNER_ID, None, draft)
        .await
        .unwrap_err();
    let [problem] = error.field_problems.as_slice() else {
        panic!("expected one field problem: {error}");
    };
    assert_eq!(problem.path, "schedule.expression");
    assert_eq!(problem.code, "invalid_cron");
}

#[tokio::test]
async fn finished_reviews_leave_the_queue_but_stay_in_activity() {
    let harness = Harness::scanned().await;
    let activity = ActivityStore::new(harness.database.pool());
    let policy = harness
        .save(PolicyDraft {
            review: true,
            ..policy(false)
        })
        .await;
    let run = harness.plan(&policy, false).await;
    let request = async |filter| {
        activity
            .page(OWNER_ID, filter, None, None, None)
            .await
            .unwrap()
            .events
            .into_iter()
            .find(|event| event.run_id == Some(run) && event.status == "awaiting_review")
            .map(|event| event.id)
    };
    let event = request(TimelineFilter::Review).await.unwrap();
    let store = &harness.service.store;
    let detail = store.run(OWNER_ID, run).await.unwrap();
    let remaining = store
        .review(
            OWNER_ID,
            run,
            detail.run.review_token,
            Some(&[detail.writes[0].id]),
            ReviewDecision::Skip,
        )
        .await
        .unwrap();
    assert_eq!(request(TimelineFilter::Review).await, Some(event));
    store
        .review(
            OWNER_ID,
            run,
            remaining.run.review_token,
            None,
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    assert_eq!(request(TimelineFilter::Review).await, None);
    assert_eq!(request(TimelineFilter::All).await, Some(event));
}

#[tokio::test]
async fn a_due_trigger_materializes_once_before_a_planner_runs() {
    let harness = Harness::start().await;
    let policy = harness.save(policy(true)).await;
    sqlx::query(
        r#"
UPDATE sync_policies
SET pending_at = CURRENT_TIMESTAMP - INTERVAL '1 second'
WHERE id = $1
"#,
    )
    .bind(policy.id)
    .execute(&harness.database.pool())
    .await
    .unwrap();
    let store = &harness.service.store;
    let (one, two) = tokio::join!(store.queue_due(), store.queue_due());
    assert_ne!(one.unwrap(), two.unwrap());
    let page = store.runs(OWNER_ID, None, None, None).await.unwrap();
    let [run] = page.runs.as_slice() else {
        panic!("expected one durable scheduled run")
    };
    assert_eq!(run.status, RunStatus::Queued);
    assert_eq!(run.trigger, RunTrigger::PolicySave);
    assert!(
        store
            .policy(OWNER_ID, policy.id)
            .await
            .unwrap()
            .next_run_at
            .is_none()
    );
}

#[tokio::test]
async fn uncommitted_observation_cannot_hide_behind_an_earlier_timestamp() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let run = service
        .start(OWNER_ID, policy.id, true)
        .await
        .unwrap()
        .run
        .id;
    let pool = harness.database.pool();
    let mut writer = pool.begin().await.unwrap();
    sqlx::query(
        r#"UPDATE catalog_items
SET document = jsonb_set(document, '{state,fields,0,value,value}', '9')
WHERE source_id = $1
"#,
    )
    .bind(SOURCE)
    .execute(&mut *writer)
    .await
    .unwrap();
    assert_eq!(
        sqlx::query(
            r#"UPDATE catalog_source_updates
SET revision = revision + 1
WHERE source_id = $1
"#
        )
        .bind(SOURCE)
        .execute(&mut *writer)
        .await
        .unwrap()
        .rows_affected(),
        1
    );
    assert!(service.plan_next().await.unwrap());
    let preview = service.store.run(OWNER_ID, run).await.unwrap();
    assert!(!preview.writes.is_empty());
    assert!(
        preview
            .writes
            .iter()
            .all(|write| write.document.fields[0].value != Some(ItemValue::Count(9)))
    );
    writer.commit().await.unwrap();
    assert!(
        service
            .store
            .review(
                OWNER_ID,
                run,
                preview.run.review_token,
                None,
                ReviewDecision::Approve
            )
            .await
            .is_err()
    );
    assert!(!service.execute_next().await.unwrap());
}

#[tokio::test]
async fn delivery_batches_distinct_items_and_reads_back_a_lost_response_without_replaying() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let queued = service.start(OWNER_ID, policy.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    let source_lease = service.store.claim_delivery().await.unwrap().unwrap();
    assert!(service.store.claim_delivery().await.unwrap().is_none());
    let preflight = service.store.claim_writes(&source_lease, 2).await.unwrap();
    assert_eq!(preflight.len(), 2);
    assert!(
        preflight
            .iter()
            .all(|write| write.attempts == 0 && write.status == WriteStatus::Queued)
    );
    sqlx::query(
        r#"
UPDATE sync_deliveries SET expires_at = CURRENT_TIMESTAMP - INTERVAL '1 second'
WHERE source_id = $1
"#,
    )
    .bind(DESTINATION)
    .execute(&harness.database.pool())
    .await
    .unwrap();
    assert!(service.execute_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    assert!(!service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_eq!(result.run.status, RunStatus::Failed);
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|write| write.status == WriteStatus::Applied)
            .count(),
        3
    );
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|write| write.status == WriteStatus::Uncertain)
            .count(),
        1
    );
    let batches = harness.gateway.received_batches.lock().unwrap().clone();
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
    let mut lost = batches[0].clone();
    lost.sort();
    assert!(
        harness
            .gateway
            .reads
            .lock()
            .unwrap()
            .windows(2)
            .any(|last| last == [lost.clone(), lost.clone()])
    );
    let later = service.start(OWNER_ID, policy.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    let later = service.store.run(OWNER_ID, later.run.id).await.unwrap();
    assert_eq!(later.writes.len(), 1);
    assert_eq!(later.writes[0].status, WriteStatus::Uncertain);
    assert_eq!(*harness.gateway.received_batches.lock().unwrap(), batches);
    let lost = result
        .writes
        .iter()
        .find(|write| write.status == WriteStatus::Uncertain)
        .unwrap();
    let lost_key = lost.document.item_key.clone();
    assert!(
        service
            .store
            .resolve_attempt(
                OWNER_ID,
                queued.run.id,
                lost.id,
                2,
                AttemptAction::CheckAgain
            )
            .await
            .is_err()
    );
    service
        .store
        .resolve_attempt(
            OWNER_ID,
            queued.run.id,
            lost.id,
            1,
            AttemptAction::Acknowledge,
        )
        .await
        .unwrap();
    assert!(!service.execute_next().await.unwrap());
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .insert(lost_key.clone(), 5);
    service
        .store
        .resolve_attempt(
            OWNER_ID,
            queued.run.id,
            lost.id,
            1,
            AttemptAction::CheckAgain,
        )
        .await
        .unwrap();
    assert!(service.execute_next().await.unwrap());
    let confirmed = service.store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_eq!(confirmed.run.status, RunStatus::Completed);
    assert_eq!(*harness.gateway.received_batches.lock().unwrap(), batches);
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .insert(lost_key.clone(), 0);
    let target = service.catalog.store.target(DESTINATION).await.unwrap();
    service
        .catalog
        .store
        .record(&target, &item(&lost_key, 0))
        .await
        .unwrap();
    let independent = service.start(OWNER_ID, policy.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    assert_eq!(
        service
            .store
            .run(OWNER_ID, independent.run.id)
            .await
            .unwrap()
            .run
            .status,
        RunStatus::Completed
    );
    assert_eq!(
        harness.gateway.received_batches.lock().unwrap()[2],
        vec![lost_key]
    );
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|w| w.outcome.as_deref() == Some("observed"))
            .count(),
        1
    );
    let applied = result
        .writes
        .iter()
        .find(|write| write.outcome.as_deref() == Some("changed"))
        .unwrap();
    let key = &applied.document.item_key;
    let target = service.catalog.store.target(DESTINATION).await.unwrap();
    let pool = harness.database.pool();
    let written_by = || {
        sqlx::query_scalar::<_, Uuid>(
            r#"
SELECT write_id
FROM catalog_field_origins
WHERE
    source_id = $1
    AND item_key = $2
    AND field_key ->> 'kind' = 'progress'
"#,
        )
        .bind(DESTINATION)
        .bind(key)
        .fetch_optional(&pool)
    };
    assert_eq!(written_by().await.unwrap(), Some(applied.id));
    service
        .catalog
        .store
        .record(&target, &item(key, 5))
        .await
        .unwrap();
    assert_eq!(written_by().await.unwrap(), Some(applied.id));
    service
        .catalog
        .store
        .record(&target, &item(key, 6))
        .await
        .unwrap();
    assert_eq!(written_by().await.unwrap(), None);
}

#[tokio::test]
async fn reassigned_item_cannot_confirm_an_earlier_dispatch_even_when_values_match() {
    recover_dispatch(true).await;
}

#[tokio::test]
async fn expired_dispatch_lease_is_recovered_by_reading_without_replaying() {
    recover_dispatch(false).await;
}

async fn recover_dispatch(reassign: bool) {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let queued = service.start(OWNER_ID, policy.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    let lease = service.store.claim_delivery().await.unwrap().unwrap();
    let writes = service.store.claim_writes(&lease, 2).await.unwrap();
    let ids: Vec<_> = writes.iter().map(|write| write.id).collect();
    let started = service
        .store
        .mark_dispatched(&lease, &ids, &[])
        .await
        .unwrap();
    assert_eq!(started.attempts.len(), 2);
    if reassign {
        let key = &writes[0].document.item_key;
        *harness.gateway.reassigned.lock().unwrap() = Some(key.clone());
        let target = service.catalog.store.target(DESTINATION).await.unwrap();
        let mut replacement = item(key, 5);
        replacement.addresses = vec![ContentAddress::reference(
            "example.tracker://media/replacement",
        )];
        service
            .catalog
            .store
            .record(&target, &replacement)
            .await
            .unwrap();
    }
    for write in &writes {
        harness
            .gateway
            .progress
            .lock()
            .unwrap()
            .insert(write.document.item_key.clone(), 5);
    }
    sqlx::query(
        r#"
UPDATE sync_deliveries SET expires_at = CURRENT_TIMESTAMP - INTERVAL '1 second'
WHERE source_id = $1
"#,
    )
    .bind(DESTINATION)
    .execute(&harness.database.pool())
    .await
    .unwrap();
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_eq!(result.run.status, RunStatus::Applying);
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|write| write.status == WriteStatus::Applied)
            .count(),
        if reassign { 1 } else { 2 }
    );
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|w| w.status == WriteStatus::Uncertain)
            .count(),
        usize::from(reassign)
    );
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn complete_scan_does_not_replace_observations_made_after_it_started() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let queued = store.queue(OWNER_ID, DESTINATION).await.unwrap();
    assert_eq!(store.claim().await.unwrap().unwrap().id, queued.id);
    store.record(&target, &item("10", 9)).await.unwrap();
    store.record(&target, &item("99", 3)).await.unwrap();
    store.retire(&target, "20").await.unwrap();
    store
        .put_page(
            &target,
            queued.id,
            &[item("10", 0), item("20", 0)],
            &["99".into()],
            Some(ScanStatus::Complete),
        )
        .await
        .unwrap();
    let current = store.items(OWNER_ID, &[DESTINATION]).await.unwrap();
    let keys = current
        .iter()
        .map(|(_, item)| item.key.as_str())
        .collect::<Vec<_>>();
    assert_eq!(keys, ["10", "30", "40", "99"]);
    assert_eq!(
        current[0].1.state.as_ref().unwrap().value(&progress()),
        Some(&Some(ItemValue::Count(9)))
    );
}

#[tokio::test]
async fn unchanged_scans_refresh_only_sightings_and_reject_replayed_pages() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let pool = harness.database.pool();
    let sighting = async || {
        sqlx::query_as::<_, (i64, Option<Uuid>, time::OffsetDateTime)>(
            r#"
SELECT item.valid_from, seen.scan_id, seen.observed_at
FROM catalog_items item
JOIN catalog_sightings seen USING (source_id, item_key)
WHERE
    source_id = $1 AND item_key = '10'
"#,
        )
        .bind(DESTINATION)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let (valid_from, previous_scan, observed_at) = sighting().await;
    store.queue(OWNER_ID, DESTINATION).await.unwrap();
    let scan = store.claim().await.unwrap().unwrap();
    let item = store
        .items(OWNER_ID, &[DESTINATION])
        .await
        .unwrap()
        .into_iter()
        .find(|(_, item)| item.key == "10")
        .unwrap()
        .1;
    let page = std::slice::from_ref(&item);
    store
        .put_page(&target, scan.id, page, &[], None)
        .await
        .unwrap();
    let current = sighting().await;
    assert_eq!(current.0, valid_from);
    assert_ne!(current.1, previous_scan);
    assert_eq!(current.1, Some(scan.id));
    assert!(current.2 > observed_at);
    assert!(
        store
            .put_page(&target, scan.id, page, &[], Some(ScanStatus::Complete))
            .await
            .is_err()
    );
    assert_eq!(sighting().await, current);
    store
        .put_page(
            &target,
            scan.id,
            &[],
            &["10".into()],
            Some(ScanStatus::Complete),
        )
        .await
        .unwrap();
    assert_eq!(
        store.items(OWNER_ID, &[DESTINATION]).await.unwrap().len(),
        4
    );
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn duplicate_scan_keys_rollback_the_whole_page() {
    let harness = Harness::scanned().await;
    let store = &harness.service.catalog.store;
    let target = store.target(DESTINATION).await.unwrap();
    let before = store.items(OWNER_ID, &[DESTINATION]).await.unwrap();
    store.queue(OWNER_ID, DESTINATION).await.unwrap();
    let scan = store.claim().await.unwrap().unwrap();
    assert!(
        store
            .put_page(
                &target,
                scan.id,
                &[item("10", 8), item("20", 3), item("10", 4)],
                &[],
                Some(ScanStatus::Complete)
            )
            .await
            .is_err()
    );
    assert_eq!(before, store.items(OWNER_ID, &[DESTINATION]).await.unwrap());
    let status = store.latest(OWNER_ID, DESTINATION).await.unwrap().unwrap();
    assert_eq!(status.item_count, 0);
    assert!(status.last_complete_at.is_some());
}

#[tokio::test]
async fn a_scan_waits_out_a_rate_limit_but_not_an_unreasonable_one() {
    let harness = Harness::start().await;
    let store = &harness.service.catalog.store;
    for (delay, status) in [
        (Duration::from_millis(10), ScanStatus::Complete),
        (Duration::from_secs(3600), ScanStatus::Failed),
    ] {
        *harness.gateway.rate_limit.lock().unwrap() = Some(delay);
        harness.scan().await;
        let scan = store.latest(OWNER_ID, SOURCE).await.unwrap().unwrap();
        assert_eq!(scan.status, status);
    }
}

#[tokio::test]
async fn omitted_confirmation_is_not_absence() {
    let harness = Harness::scanned().await;
    *harness.gateway.scan_gap.lock().unwrap() = true;
    *harness.gateway.omit.lock().unwrap() = true;
    harness.scan().await;
    let scan = harness
        .service
        .catalog
        .store
        .latest(OWNER_ID, DESTINATION)
        .await
        .unwrap()
        .unwrap();
    let report = serde_json::to_value(scan).unwrap();
    assert_eq!(report["confirmationsPending"], true, "{report}");
    assert_eq!(
        harness
            .service
            .catalog
            .store
            .items(OWNER_ID, &[DESTINATION])
            .await
            .unwrap()
            .len(),
        4
    );
}

#[tokio::test]
async fn unavailable_input_does_not_authorize_an_automatic_plan() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let progress = harness.save(policy(true)).await;
    *harness.gateway.unavailable.lock().unwrap() = true;
    let descriptions = || {
        harness
            .gateway
            .descriptions
            .load(std::sync::atomic::Ordering::Relaxed)
    };
    let before = descriptions();
    let offline = service
        .preview_request(OWNER_ID, &progress.draft.request)
        .await
        .unwrap();
    assert_eq!(offline.writes.len(), 4);
    assert_eq!(before, descriptions());
    assert!(harness.gateway.lookups.lock().unwrap().is_empty());
    assert!(
        service
            .save_policy(
                OWNER_ID,
                Some((progress.id, progress.revision)),
                policy(true)
            )
            .await
            .is_err()
    );
    let queued = service.start(OWNER_ID, progress.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert!(!service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert!(result.writes.is_empty());
    assert!(result.run.finding_count > 0);
}

#[tokio::test]
async fn offline_work_is_retried_and_a_verified_noop_closes_only_its_generation() {
    let h = Harness::scanned().await;
    let service = &h.service;
    let policy = h.save(policy(true)).await;
    let pool = h.database.pool();
    let pending = || {
        sqlx::query_scalar::<_, bool>(
            "SELECT verified < requested FROM sync_policy_sources
WHERE policy_id = $1 AND source_id = $2",
        )
        .bind(policy.id)
        .bind(DESTINATION)
        .fetch_one(&pool)
    };
    *h.gateway.unavailable.lock().unwrap() = true;
    service.start(OWNER_ID, policy.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert!(pending().await.unwrap());
    *h.gateway.unavailable.lock().unwrap() = false;
    h.gateway
        .progress
        .lock()
        .unwrap()
        .extend(["10", "20", "30", "40"].map(|k| (k.into(), 5)));
    h.scan().await;
    sqlx::query("UPDATE sync_policy_sources SET retry_at = current_timestamp")
        .execute(&pool)
        .await
        .unwrap();
    assert!(service.store.queue_due().await.unwrap());
    assert!(pending().await.unwrap());
    assert!(service.plan_next().await.unwrap());
    assert!(!pending().await.unwrap());
    assert!(!service.execute_next().await.unwrap());
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn deselection_pauses_routes_and_keeps_possible_dispatches() {
    let h = Harness::scanned().await;
    let service = &h.service;
    let policy = h.save(policy(true)).await;
    let run = service
        .start(OWNER_ID, policy.id, false)
        .await
        .unwrap()
        .run
        .id;
    service.plan_next().await.unwrap();
    let delivery = service.store.claim_delivery().await.unwrap().unwrap();
    let write = service
        .store
        .claim_writes(&delivery, 1)
        .await
        .unwrap()
        .pop()
        .unwrap();
    service
        .store
        .mark_dispatched(&delivery, &[write.id], &[])
        .await
        .unwrap();
    let repo =
        PostgresConnectionRepository::new(h.database.pool(), ConnectionMasterKey::new([7; 32]));
    let connection = support::connection_id(DESTINATION);
    assert!(
        repo.select_connection_sources(connection, vec![], false)
            .await
            .is_err()
    );
    repo.select_connection_sources(connection, vec![], true)
        .await
        .unwrap();
    assert!(
        !service
            .store
            .policy(OWNER_ID, policy.id)
            .await
            .unwrap()
            .draft
            .enabled
    );
    let result = service.store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(result.writes.len(), 4);
    for stored in result.writes {
        assert_eq!(
            stored.status,
            if stored.id == write.id {
                WriteStatus::Uncertain
            } else {
                WriteStatus::Blocked
            }
        );
    }
    h.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn drift_before_preview_cannot_bypass_an_existing_status_writer() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let progress = harness.save(policy(true)).await;
    let mut status = policy(true);
    status.name = "Protect independent status writer".into();
    status.request.selections = vec![Selected {
        data: Selection::Status,
        resolver: Resolver::Precedence,
    }];
    service.save_policy(OWNER_ID, None, status).await.unwrap();
    *harness.gateway.drift.lock().unwrap() = true;
    let queued = service.start(OWNER_ID, progress.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert!(!service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_eq!(result.impact.pending, 4);
    assert_eq!(result.impact.status_changes, 4);
    assert!(
        service
            .store
            .review(
                OWNER_ID,
                queued.run.id,
                result.run.review_token,
                None,
                ReviewDecision::Approve
            )
            .await
            .is_err()
    );
    let blocked = service.store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_eq!(blocked.writes.len(), 4);
    assert!(
        blocked
            .writes
            .iter()
            .all(|write| write.status == WriteStatus::Blocked && write.attempts == 0)
    );
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

fn list(id: Uuid) -> Field {
    Field::Membership {
        list: if id == SOURCE { "planned" } else { "weekend" }.into(),
    }
}

#[tokio::test]
async fn list_removals_and_note_replacements_survive_review_and_incomplete_scans_suppress_removals()
{
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let catalog = &service.catalog.store;
    for (id, member, note) in [(SOURCE, false, "  new  "), (DESTINATION, true, "old")] {
        let target = catalog.target(id).await.unwrap();
        let mut entry = item("10", 0);
        entry.state.as_mut().unwrap().fields.extend([
            FieldValue {
                field: list(id),
                value: Some(ItemValue::Flag(member)),
                changed_at: None,
            },
            FieldValue {
                field: Field::Note,
                value: Some(ItemValue::Text(note.into())),
                changed_at: None,
            },
        ]);
        catalog.record(&target, &entry).await.unwrap();
    }

    let mut draft = policy(true);
    draft.request.memberships = vec![MembershipRoute {
        source: SOURCE,
        source_list: "planned".into(),
        destination: DESTINATION,
        destination_list: "weekend".into(),
        mirror: true,
    }];
    draft.request.selections = vec![Selected {
        data: Selection::Notes,
        resolver: Resolver::Unanimous,
    }];
    let policy = harness.save(draft).await;
    let id = harness.plan(&policy, false).await;
    let detail = service.store.run(OWNER_ID, id).await.unwrap();
    assert_eq!(detail.run.status, RunStatus::AwaitingReview);
    assert_eq!(detail.impact.pending, 1);
    assert_eq!(detail.impact.list_removals, 1);
    assert_eq!(detail.impact.completion_changes, 0);
    assert_eq!(detail.impact.note_changes, 1);
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());

    sqlx::query("UPDATE catalog_scans SET status = 'partial' WHERE source_id = $1")
        .bind(SOURCE)
        .execute(&harness.database.pool())
        .await
        .unwrap();
    let preview = service
        .preview_request(OWNER_ID, &policy.draft.request)
        .await
        .unwrap();
    assert_eq!(preview.writes.len(), 1);
    assert_eq!(
        preview.writes[0].fields,
        [FieldValue {
            field: Field::Note,
            value: Some(ItemValue::Text("  new  ".into())),
            changed_at: None
        }]
    );
}

#[tokio::test]
async fn review_impact_counts_unseen_pages_and_excludes_decided_writes() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let saved = harness.save(policy(true)).await;
    let run = service
        .start(OWNER_ID, saved.id, true)
        .await
        .unwrap()
        .run
        .id;
    let store = &service.store;
    let claim = store.claim_plan().await.unwrap().unwrap();
    let mut plan = service
        .preview_request(OWNER_ID, &saved.draft.request)
        .await
        .unwrap();
    let mut example = plan.writes.pop().unwrap();
    example.fields.push(FieldValue {
        field: Field::Rating,
        value: None,
        changed_at: None,
    });
    example
        .effects
        .channels
        .extend([Selection::History, Selection::Rating]);
    plan.writes = (0..30)
        .map(|n| {
            let mut write = example.clone();
            write.item_key = n.to_string();
            write
        })
        .collect();
    store.finish_plan(&claim, Ok(plan)).await.unwrap();
    let first = store.run(OWNER_ID, run).await.unwrap();
    assert!(first.next_write_cursor.is_some());
    assert!(first.writes.len() < 30);
    assert_eq!(first.impact.pending, 30);
    assert_eq!(first.impact.rating_changes, 30);
    assert_eq!(first.impact.clearances, 30);
    assert_eq!(first.impact.indirect_history, 30);
    assert_eq!(first.impact.history, 0);
    let remaining = store
        .review(
            OWNER_ID,
            run,
            first.run.review_token,
            Some(&[first.writes[0].id]),
            ReviewDecision::Skip,
        )
        .await
        .unwrap();
    assert_eq!(remaining.impact.pending, 29);
    assert_eq!(remaining.impact.indirect_history, 29);
    let next = store
        .run_writes(OWNER_ID, run, first.next_write_cursor)
        .await
        .unwrap();
    assert!(next.next_cursor.is_none());
    let pending = first
        .writes
        .iter()
        .skip(1)
        .chain(&next.writes)
        .map(|write| write.id)
        .collect::<Vec<_>>();
    let done = store
        .review(
            OWNER_ID,
            run,
            remaining.run.review_token,
            Some(&pending),
            ReviewDecision::Skip,
        )
        .await
        .unwrap();
    assert_eq!(done.impact.pending, 0);
    assert_eq!(done.impact.clearances, 0);
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn expanded_effects_require_review_even_without_a_competing_policy() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let saved = harness.save(policy(true)).await;
    *harness.gateway.drift.lock().unwrap() = true;
    let queued = service.start(OWNER_ID, saved.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert!(!service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_eq!(result.impact.pending, 4);
    assert_eq!(result.impact.status_changes, 4);
    assert!(result.run.finding_count > 0);
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn newly_declared_effect_prevents_delivery() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let queued = service.start(OWNER_ID, policy.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    *harness.gateway.drift.lock().unwrap() = true;
    assert!(service.execute_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_eq!(result.writes.len(), 4);
    assert!(
        result
            .writes
            .iter()
            .all(|w| w.status == WriteStatus::Blocked && w.attempts == 0)
    );
    assert!(harness.gateway.received_batches.lock().unwrap().is_empty());
}

#[tokio::test]
async fn partial_state_readback_keeps_individual_receipts_without_replaying() {
    let harness = Harness::scanned().await;
    let service = &harness.service;
    let edit = Edit {
        fields: vec![
            FieldValue {
                field: progress(),
                value: Some(ItemValue::Count(5)),
                changed_at: None,
            },
            FieldValue {
                field: Field::Status,
                value: Some(ItemValue::Status(trakkin::models::catalog::Status::Active)),
                changed_at: None,
            },
        ],
        lock: None,
    };
    let run = service
        .edit(OWNER_ID, DESTINATION, "10", edit)
        .await
        .unwrap()
        .run
        .id;
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, run).await.unwrap();
    let write = &result.writes[0];
    assert_eq!(write.status, WriteStatus::Uncertain);
    assert_eq!(write.effect_receipts.len(), 2);
    assert!(
        write
            .effect_receipts
            .iter()
            .all(|r| r.confirmed == (r.field == Some(progress())))
    );
    assert!(!service.execute_next().await.unwrap());
    assert_eq!(harness.gateway.received_batches.lock().unwrap().len(), 1);
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn partial_native_reply_reads_back_only_the_omission() {
    let harness = Harness::scanned().await;
    *harness.gateway.partial.lock().unwrap() = true;
    let service = &harness.service;
    let policy = harness.save(policy(false)).await;
    let queued = service.start(OWNER_ID, policy.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    let result = service.store.run(OWNER_ID, queued.run.id).await.unwrap();
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|w| w.status == WriteStatus::Applied)
            .count(),
        1
    );
    assert_eq!(
        result
            .writes
            .iter()
            .filter(|w| w.status == WriteStatus::Uncertain)
            .count(),
        1
    );
    let batches = harness.gateway.received_batches.lock().unwrap();
    assert_eq!(batches.len(), 1);
    let reads = harness.gateway.reads.lock().unwrap();
    assert_eq!(reads.len(), 2);
    assert_eq!(reads[1], batches[0][1..]);
}

#[tokio::test]
async fn a_finished_scan_retires_only_confirmed_absences() {
    let harness = Harness::scanned().await;
    *harness.gateway.scan_gap.lock().unwrap() = true;
    harness
        .gateway
        .progress
        .lock()
        .unwrap()
        .insert("40".into(), 3);
    let catalog = &harness.service.catalog;
    catalog.store.queue(OWNER_ID, DESTINATION).await.unwrap();
    assert!(catalog.scan_next().await.unwrap());
    let items = catalog.store.items(OWNER_ID, &[DESTINATION]).await.unwrap();
    assert_eq!(
        items
            .iter()
            .map(|(_, item)| item.key.as_str())
            .collect::<Vec<_>>(),
        ["10", "30", "40"]
    );
    assert_eq!(
        items[2].1.state.as_ref().unwrap().value(&progress()),
        Some(&Some(ItemValue::Count(3)))
    );
    assert_eq!(
        *harness.gateway.reads.lock().unwrap(),
        [vec!["20", "30", "40"]]
    );
}

#[tokio::test]
async fn a_native_catalog_cannot_fill_both_roles_via_different_distribution_sources() {
    let harness = Harness::start().await;
    let pool = harness.database.pool();
    for (source, publisher) in [
        (SOURCE, Uuid::from_u128(91)),
        (DESTINATION, Uuid::from_u128(92)),
    ] {
        sqlx::query("UPDATE connections SET provider_id = $2 WHERE id = $1")
            .bind(support::connection_id(source))
            .bind(format!("{publisher}/org.example.library"))
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE sources SET provider_key_value = 'library:42' WHERE id = $1")
            .bind(source)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE accounts SET provider_key_value = 'server:1' WHERE id = $1")
            .bind(support::account_id(source))
            .execute(&pool)
            .await
            .unwrap();
    }
    let error = harness
        .service
        .save_policy(OWNER_ID, None, policy(true))
        .await
        .unwrap_err();
    assert!(error.message.contains("same native catalog"), "{error}");
}

async fn aliased_destinations() -> Harness {
    let harness = Harness::start().await;
    let pool = harness.database.pool();
    support::seed_source(&pool, ALIAS).await;
    sqlx::query("UPDATE sources SET provider_key_value = $2 WHERE id = $1")
        .bind(ALIAS)
        .bind(DESTINATION.to_string())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE accounts SET provider_key_value = $2 WHERE id = $1")
        .bind(support::account_id(ALIAS))
        .bind(support::account_id(DESTINATION).to_string())
        .execute(&pool)
        .await
        .unwrap();
    harness.scan().await;
    let catalog = &harness.service.catalog;
    catalog.store.queue(OWNER_ID, ALIAS).await.unwrap();
    assert!(catalog.scan_next().await.unwrap());
    harness
}

async fn queue_alias(service: &SyncService, target: Uuid) {
    let mut draft = policy(false);
    draft.request.destinations = vec![target];
    let saved = service.save_policy(OWNER_ID, None, draft).await.unwrap();
    service.start(OWNER_ID, saved.id, false).await.unwrap();
    assert!(service.plan_next().await.unwrap());
}

#[tokio::test]
async fn a_lock_follows_the_remote_principal_across_credentials() {
    let harness = aliased_destinations().await;
    let service = &harness.service;
    service
        .put_lock(
            OWNER_ID,
            DESTINATION,
            "10",
            trakkin::storage::sync::LockMode::Permanent,
            progress(),
        )
        .await
        .unwrap();
    assert_eq!(service.store.locks(ALIAS, "10").await.unwrap().len(), 1);
    assert!(service.store.locks(SOURCE, "10").await.unwrap().is_empty());
    service
        .store
        .unlock(ALIAS, "10", &progress())
        .await
        .unwrap();
    assert!(
        service
            .store
            .locks(DESTINATION, "10")
            .await
            .unwrap()
            .is_empty()
    );
    harness.database.shutdown().await.unwrap();
}

#[tokio::test]
async fn alias_delivery_leases_exclude_a_second_native_writer() {
    let harness = aliased_destinations().await;
    let service = &harness.service;
    queue_alias(service, DESTINATION).await;
    queue_alias(service, ALIAS).await;
    let store = &service.store;
    let (a, b) = tokio::try_join!(store.claim_delivery(), store.claim_delivery()).unwrap();
    assert_ne!(a.is_some(), b.is_some());
    let lease = a.or(b).unwrap();
    assert!(store.claim_delivery().await.unwrap().is_none());
    sqlx::query("UPDATE sync_deliveries SET expires_at = current_timestamp")
        .execute(&harness.database.pool())
        .await
        .unwrap();
    let next = store.claim_delivery().await.unwrap().unwrap();
    store.release_delivery(&lease).await.unwrap();
    assert!(store.claim_delivery().await.unwrap().is_none());
    assert_eq!(store.claim_writes(&next, 4).await.unwrap().len(), 4);
}

#[tokio::test]
async fn alias_delivery_cannot_replay_an_unresolved_effect() {
    let harness = aliased_destinations().await;
    let service = &harness.service;
    queue_alias(service, DESTINATION).await;
    assert!(service.execute_next().await.unwrap());
    assert!(service.execute_next().await.unwrap());
    queue_alias(service, ALIAS).await;
    let store = &service.store;
    let next = store.claim_delivery().await.unwrap().unwrap();
    assert_eq!(next.source_id, ALIAS);
    let mut unresolved = Vec::new();
    for write in store.claim_writes(&next, 4).await.unwrap() {
        if store.has_unconfirmed_write(&write).await.unwrap() {
            unresolved.push(write.document.item_key.clone());
        }
    }
    assert_eq!(
        unresolved,
        harness.gateway.received_batches.lock().unwrap()[0][1..]
    );
}

#[tokio::test]
async fn alias_delivery_must_not_target_the_same_account_twice() {
    let harness = aliased_destinations().await;
    let mut draft = policy(true);
    draft.request.destinations.push(ALIAS);
    assert!(
        harness
            .service
            .save_policy(OWNER_ID, None, draft)
            .await
            .is_err()
    );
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

fn progress() -> Field {
    Field::Progress {
        axis: "episode".into(),
    }
}
