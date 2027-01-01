use trakkin::models::catalog::RatingScale;

use super::*;
use crate::support::mappings::Followed;

const RULES: &str = "
a://show :: episode(order=aired, episode=1..12) <=> b://show :: episode(order=aired, episode=1..12)

a://7 <=> a://show :: episode(order=aired, episode=7)

a://7 <=> a://show :: episode(order=dvd, episode=4)

a://show :: episode(order=dvd, episode=4) <=> b://show :: episode(order=aired, episode=7)

b://7 <=> b://show :: episode(order=aired, episode=7)

b://2 <=> b://show :: episode(order=aired, episode=2)

b://8 <=> b://show :: episode(order=aired, episode=8)
";

struct Episodes {
    adds_show: bool,
    written: Mutex<BTreeMap<String, Operation>>,
}

fn episode(key: &str, source: bool, tracked: bool, rated: bool) -> Item {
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
            ..super::tracked(vec![value(
                Field::Rating,
                rated.then(|| ItemValue::Rating(key.into())),
            )])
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
                ["2", "7", "8"]
                    .map(|key| episode(key, true, true, true))
                    .into()
            } else {
                Vec::new()
            },
            cursor: None,
            complete: target.id != SOURCE,
        })
    }

    async fn describe(&self, target: &SourceTarget) -> Result<Profile, Error> {
        let writable = target.id == DESTINATION;
        let rating = FieldProfile {
            scale: Some(RatingScale {
                minimum: "0".into(),
                minimum_exclusive: false,
                maximum: "10".into(),
                step: "1".into(),
            }),
            ..capability(Field::Rating, writable)
        };
        Ok(Profile {
            lookup_namespaces: ["b".into()].into(),
            identity_namespaces: ["a".into(), "b".into()].into(),
            maximum_writes: 1,
            capability_profiles: vec![CapabilityProfile {
                creatable: writable,
                ..capabilities("episode", vec![rating])
            }],
            ..Default::default()
        })
    }

    async fn lookup(&self, _: &SourceTarget, refs: Vec<String>) -> Result<Vec<Lookup>, Error> {
        Ok(refs
            .into_iter()
            .map(|reference| {
                let key = reference.strip_prefix("b://").unwrap();
                let outcome = Ok(vec![episode(key, false, false, false)]);
                Lookup { reference, outcome }
            })
            .collect())
    }

    async fn get_items(
        &self,
        _: &SourceTarget,
        keys: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        let written = self.written.lock().unwrap();
        Ok(keys
            .into_iter()
            .map(|key| {
                let rated = written.contains_key(&key);
                let tracked = rated || self.adds_show && !written.is_empty();
                let current = episode(&key, false, tracked, rated);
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
        let created = episode(&write.item, false, true, true);
        assert_eq!(write.fields, created.state.as_ref().unwrap().fields);
        self.written
            .lock()
            .unwrap()
            .insert(write.item.clone(), write.operation);
        Ok(BTreeMap::from([(
            write.item,
            WriteOutcome::Applied(Box::new(created)),
        )]))
    }
}

#[tokio::test]
async fn episodes_are_added_one_by_one_across_a_restart_except_denied_ones() {
    for (adds_show, second) in [(false, Operation::Create), (true, Operation::Update)] {
        let harness = Harness::open(Episodes {
            adds_show,
            written: Mutex::default(),
        })
        .await;
        let store = &harness.service.store;
        let followed = Followed::import(&harness.database, RULES).await;
        mappings::save(&followed.store, "# Different cuts\na://7 !<=> b://7").await;
        harness.scan().await;
        let mut draft = policy(true);
        draft.request.rules.create_entries = true;
        draft.request.selections = vec![selected(Selection::Rating, Resolver::Precedence)];
        let policy = harness.save(draft).await;
        let run = harness.plan(&policy, true).await;
        assert_eq!(run.writes.len(), 2, "{:?}", run.writes);
        harness.approve(&run).await.unwrap();
        assert!(harness.service.execute_next().await.unwrap());
        assert_eq!(harness.gateway.written.lock().unwrap().len(), 1);

        let (database, gateway) = (&harness.database, harness.gateway.clone());
        let restarted = sync::open(&database.pool, database.path(), gateway).await;
        assert!(restarted.execute_next().await.unwrap());
        assert!(!restarted.execute_next().await.unwrap());
        let result = store.run(ADMIN_ID, run.run.id).await.unwrap();
        for write in result.writes {
            let state = (write.status, write.attempts);
            assert_eq!(state, (WriteStatus::Applied, 1), "{:?}", write.error);
        }
        let written = harness.gateway.written.lock().unwrap();
        assert!(written.keys().eq(["2", "8"]));
        // Adding an episode can add its show, which makes the next one an update.
        let second = written.values().filter(|&&operation| operation == second);
        assert_eq!(second.count(), if adds_show { 1 } else { 2 });
    }
}
