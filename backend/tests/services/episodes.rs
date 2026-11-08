use trakkin::{
    models::{
        catalog::RatingScale,
        mappings::{SaveMapping, SaveMappingSource},
    },
    services::sync::{Resolver, Selected, Selection},
    storage::mappings::MappingUpdates,
};

use super::*;

const RULES: &str = "
a://show :: episode(order=aired, episode=1..12) <=> b://show :: episode(order=aired, episode=1..12)

a://7 <=> a://show :: episode(order=aired, episode=7)

a://7 <=> a://show :: episode(order=dvd, episode=4)

a://show :: episode(order=dvd, episode=4) <=> b://show :: episode(order=aired, episode=7)

b://7 <=> b://show :: episode(order=aired, episode=7)

b://2 <=> b://show :: episode(order=aired, episode=2)

b://8 <=> b://show :: episode(order=aired, episode=8)
";

#[derive(Default)]
struct Episodes(Mutex<Vec<String>>);

fn episode(key: &str, source: bool, tracked: bool) -> Item {
    Item {
        key: key.into(),
        title: format!("Episode {key}"),
        capability_profile: "episode".into(),
        addresses: vec![if source {
            ContentAddress::Selection {
                selection: format!("a://show :: episode(order=aired, episode={key})"),
            }
        } else {
            ContentAddress::reference(format!("b://{key}"))
        }],
        state: Some(State {
            tracked,
            fields: vec![FieldValue {
                field: Field::Rating,
                value: tracked.then(|| ItemValue::Rating(key.into())),
                changed_at: None,
            }],
            revision: None,
        }),
        ..Default::default()
    }
}

#[tonic::async_trait]
impl Gateway for Episodes {
    async fn list_items(
        &self,
        target: &SourceTarget,
        _: Option<String>,
        _: u32,
    ) -> Result<ItemPage, Error> {
        Ok(ItemPage {
            items: if target.id == SOURCE {
                ["2", "7", "8"].map(|key| episode(key, true, true)).into()
            } else {
                vec![]
            },
            cursor: None,
            complete: target.id != SOURCE,
        })
    }

    async fn describe(&self, target: &SourceTarget) -> Result<Profile, Error> {
        Ok(Profile {
            lookup_namespaces: ["b".into()].into(),
            identity_namespaces: ["a".into(), "b".into()].into(),
            maximum_writes: 1,
            capability_profiles: vec![CapabilityProfile {
                id: "episode".into(),
                creatable: target.id == DESTINATION,
                append_history: false,
                fields: vec![FieldProfile {
                    field: Field::Rating,
                    writable: target.id == DESTINATION,
                    clearable: false,
                    list: None,
                    note_limit: None,
                    scale: Some(RatingScale {
                        minimum: "0".into(),
                        minimum_exclusive: false,
                        maximum: "10".into(),
                        step: "1".into(),
                    }),
                }],
            }],
            ..Default::default()
        })
    }

    async fn lookup(&self, _: &SourceTarget, refs: Vec<String>) -> Result<Vec<Lookup>, Error> {
        Ok(refs
            .into_iter()
            .map(|reference| {
                let key = reference.strip_prefix("b://").unwrap();
                let outcome = Ok(vec![episode(key, false, false)]);
                Lookup { reference, outcome }
            })
            .collect())
    }

    async fn get_items(
        &self,
        _: &SourceTarget,
        keys: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        let created = self.0.lock().unwrap();
        Ok(keys
            .into_iter()
            .map(|key| {
                let current = episode(&key, false, created.contains(&key));
                (key, ItemResult::Found(Box::new(current)))
            })
            .collect())
    }

    async fn write_batch(
        &self,
        target: &SourceTarget,
        mut writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        assert_eq!(target.id, DESTINATION);
        assert_eq!(writes.len(), 1);
        let write = writes.pop().unwrap();
        assert_eq!(write.operation, trakkin::models::sync::Operation::Create);
        let created = episode(&write.item, false, true);
        assert_eq!(write.fields, created.state.as_ref().unwrap().fields);
        self.0.lock().unwrap().push(write.item.clone());
        Ok(BTreeMap::from([(
            write.item,
            WriteOutcome::Applied(Box::new(created)),
        )]))
    }
}

#[tokio::test]
async fn partial_episode_creates_survive_restart_without_bypassing_an_id_denial() {
    let dir = tempfile::tempdir().unwrap();
    let db = DatabaseRuntime::start(dir.path()).await.unwrap();
    sqlx::query("DELETE FROM mapping_sources WHERE kind = 'git'")
        .execute(&db.pool())
        .await
        .unwrap();
    support::seed(&db.pool()).await;
    let remote = tempfile::tempdir().unwrap();
    let git = GitServer::open(remote.path()).await;
    git.commit(RULES).await;
    let gateway = Arc::new(Episodes::default());
    let service = sync::open(&db, dir.path(), gateway.clone()).await;
    let mappings = &service.preview.mappings;
    mappings
        .save_source(SaveMappingSource {
            expected_fingerprint: mappings.state().await.unwrap().fingerprint,
            id: None,
            display_name: "Reviewed corpus".into(),
            url: git.remote.clone(),
            branch: "main".into(),
            interval_minutes: 1,
            enabled: true,
        })
        .await
        .unwrap();
    MappingUpdates::new(mappings.clone())
        .poll_due(time::OffsetDateTime::now_utc() + time::Duration::SECOND)
        .await
        .unwrap();
    mappings
        .save(SaveMapping {
            expected_fingerprint: mappings.state().await.unwrap().fingerprint,
            record: "# Different cuts\na://7 !<=> b://7".into(),
            replaces: None,
        })
        .await
        .unwrap();
    sync::scan(&service.catalog, [SOURCE, DESTINATION]).await;
    let mut draft = policy(true);
    draft.request.rules.create_entries = true;
    draft.request.selections = vec![Selected {
        data: Selection::Rating,
        resolver: Resolver::Precedence,
    }];
    let policy = service.save_policy(OWNER_ID, None, draft).await.unwrap();
    let run = service
        .start(OWNER_ID, policy.id, true)
        .await
        .unwrap()
        .run
        .id;
    assert!(service.plan_next().await.unwrap());
    let plan = service.store.run(OWNER_ID, run).await.unwrap();
    assert_eq!(
        plan.writes.len(),
        2,
        "{}",
        serde_json::to_string(&plan).unwrap()
    );
    service
        .store
        .review(
            OWNER_ID,
            run,
            plan.run.review_token,
            None,
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    assert!(service.execute_next().await.unwrap());
    assert_eq!(gateway.0.lock().unwrap().len(), 1);
    drop(service);
    db.shutdown().await.unwrap();
    let db = DatabaseRuntime::start(dir.path()).await.unwrap();
    let service = sync::open(&db, dir.path(), gateway.clone()).await;
    assert!(service.execute_next().await.unwrap());
    assert!(!service.execute_next().await.unwrap());
    let mut created = gateway.0.lock().unwrap().clone();
    created.sort();
    assert_eq!(created, ["2", "8"]);
    let result = service.store.run(OWNER_ID, run).await.unwrap();
    assert!(
        result
            .writes
            .iter()
            .all(|w| w.status == WriteStatus::Applied && w.attempts == 1)
    );
    db.shutdown().await.unwrap();
}
