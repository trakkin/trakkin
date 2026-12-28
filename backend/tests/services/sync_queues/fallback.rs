use super::*;
use crate::support::database::prepared_directory;

const SERIES: &str = "first://series/1";

#[derive(Default)]
struct Library {
    requests: Mutex<Vec<Vec<String>>>,
}

fn position(root: &str, n: u32) -> ContentAddress {
    ContentAddress::Selection {
        selection: format!("{root} :: episode(episode={n})"),
    }
}

fn entry(key: &str, address: ContentAddress, played: bool) -> Item {
    Item {
        key: key.into(),
        capability_profile: "video".into(),
        title: key.into(),
        addresses: vec![address],
        state: Some(State {
            tracked: played,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Some(ItemValue::Flag(played)),
                changed_at: None,
            }],
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[tonic::async_trait]
impl Gateway for Library {
    async fn list_items(
        &self,
        target: &SourceTarget,
        _: Option<String>,
        _: u32,
    ) -> Result<ItemPage, Error> {
        let mut items = Vec::new();
        if target.id == SOURCE {
            for n in 1..=9 {
                let mut item = entry(
                    &format!("source-{n}"),
                    ContentAddress::reference(format!("local://{n}")),
                    true,
                );
                let first = if n <= 3 {
                    position(SERIES, n)
                } else {
                    ContentAddress::reference(format!("first://{n}"))
                };
                item.alternates = vec![first, ContentAddress::reference(format!("other://{n}"))];
                items.push(item);
            }
        } else {
            items.push(entry("parent", ContentAddress::reference(SERIES), true));
            for reference in ["other://8", "first://9"] {
                let mut tracked = entry(reference, ContentAddress::reference(reference), false);
                tracked.state.as_mut().unwrap().tracked = true;
                items.push(tracked);
            }
        }
        Ok(ItemPage {
            items,
            cursor: None,
            complete: true,
        })
    }

    async fn describe(&self, target: &SourceTarget) -> Result<Profile, Error> {
        let destination = target.id == DESTINATION;
        Ok(Profile {
            identity_namespaces: if destination {
                ["first".into(), "other".into()].into()
            } else {
                ["local".into()].into()
            },
            lookup_namespaces: if destination {
                ["first".into(), "other".into()].into()
            } else {
                Default::default()
            },
            capability_profiles: vec![CapabilityProfile {
                id: "video".into(),
                creatable: destination,
                removable: false,
                append_history: false,
                fields: vec![FieldProfile {
                    field: Field::Completed,
                    writable: destination,
                    clearable: false,
                    list: None,
                    note_limit: None,
                    scale: None,
                }],
            }],
            maximum_writes: 1,
            ..Default::default()
        })
    }

    async fn lookup(&self, _: &SourceTarget, refs: Vec<String>) -> Result<Vec<Lookup>, Error> {
        self.requests.lock().unwrap().push(refs.clone());
        Ok(refs
            .into_iter()
            .map(|reference| {
                let outcome = match reference.as_str() {
                    SERIES => Ok(vec![
                        entry("one", position(SERIES, 1), false),
                        entry("three-a", position(SERIES, 3), false),
                        entry("three-b", position(SERIES, 3), false),
                    ]),
                    "first://4" => Err(Failure::unsupported()),
                    "first://5" => Err(Failure::new(FailureKind::RateLimited, "Busy")),
                    "first://6" | "first://8" => Ok(Vec::new()),
                    "first://7" => Err(Failure::new(FailureKind::Conflict, "Multiple matches")),
                    _ => Ok(vec![entry(
                        &reference,
                        ContentAddress::reference(&reference),
                        false,
                    )]),
                };
                Lookup { reference, outcome }
            })
            .collect())
    }

    async fn get_items(
        &self,
        _: &SourceTarget,
        _: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        unreachable!()
    }

    async fn write_batch(
        &self,
        _: &SourceTarget,
        _: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        unreachable!()
    }
}

#[tokio::test]
async fn fallback_retries_only_missing_or_unsupported_positions() {
    let dir = prepared_directory().await;
    let db = mappings::isolated_database(dir.path()).await;
    catalog::seed(&db.pool()).await;
    let gateway = Arc::new(Library::default());
    let service = sync::open(&db, dir.path(), gateway.clone()).await;
    sync::scan(&service.catalog, [SOURCE, DESTINATION]).await;
    let mut draft = policy(true);
    draft.request.rules.create_entries = true;
    let policy = service.save_policy(OWNER_ID, None, draft).await.unwrap();
    for _ in 0..2 {
        let run = service
            .start(OWNER_ID, policy.id, true)
            .await
            .unwrap()
            .run
            .id;
        assert!(service.plan_next().await.unwrap());
        let plan = service.store.run(OWNER_ID, run).await.unwrap();
        let requests = std::mem::take(&mut *gateway.requests.lock().unwrap());
        assert_eq!(
            requests,
            [
                vec!["first://4", "first://5", "first://6", "first://7"],
                vec!["first://8", SERIES],
                vec!["other://2", "other://4", "other://6"],
            ]
        );
        let writes = plan
            .writes
            .iter()
            .map(|row| {
                let write = &row.document;
                let proof = write.contributors.first().unwrap();
                (
                    write.item_key.as_str(),
                    proof.matched_via.as_deref().unwrap(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(
            writes,
            BTreeMap::from([
                ("one", "first://series/1 :: episode(episode=1)"),
                ("other://2", "other://2"),
                ("other://4", "other://4"),
                ("other://6", "other://6"),
                ("other://8", "other://8"),
                ("first://9", "first://9"),
            ])
        );
        let groups = service
            .store
            .findings(OWNER_ID, Some(run), None)
            .await
            .unwrap()
            .groups;
        assert!(
            groups
                .iter()
                .any(|g| g.kind == FindingKind::IdentifierConflict)
        );
        assert!(
            groups
                .iter()
                .any(|g| g.kind == FindingKind::LookupFailed && g.count == 2)
        );
    }
    db.shutdown().await.unwrap();
}
