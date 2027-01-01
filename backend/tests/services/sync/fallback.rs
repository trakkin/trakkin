use super::*;

const SERIES: &str = "first://series/1";

/// Finds episodes of a series and a few videos through two kinds of identifiers.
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
            ..tracked(vec![value(Field::Completed, ItemValue::Flag(played))])
        }),
        ..Default::default()
    }
}

#[tonic::async_trait]
impl Gateway for Library {
    async fn list_items(
        &self,
        target: &LibraryTarget,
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

    async fn describe(&self, target: &LibraryTarget) -> Result<Profile, Error> {
        let writable = target.id == DESTINATION;
        let remote = BTreeSet::from(["first".into(), "other".into()]);
        Ok(Profile {
            identity_namespaces: if writable {
                remote.clone()
            } else {
                ["local".into()].into()
            },
            lookup_namespaces: if writable { remote } else { BTreeSet::new() },
            capability_profiles: vec![CapabilityProfile {
                creatable: writable,
                ..capabilities("video", vec![capability(Field::Completed, writable)])
            }],
            maximum_writes: 1,
            ..Default::default()
        })
    }

    async fn lookup(&self, _: &LibraryTarget, refs: Vec<String>) -> Result<Vec<Lookup>, Error> {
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
        _: &LibraryTarget,
        _: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        unreachable!()
    }

    async fn write_batch(
        &self,
        _: &LibraryTarget,
        _: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        unreachable!()
    }
}

#[tokio::test]
async fn other_identifiers_are_only_tried_for_what_the_first_ones_did_not_find() {
    let harness = Harness::open(Library::default()).await;
    harness.scan().await;
    let mut draft = policy(true);
    draft.route.rules.create_entries = true;
    let policy = harness.save(draft).await;
    // Nothing is remembered from the first run.
    for _ in 0..2 {
        let run = harness.plan(&policy, true).await;
        let requests = std::mem::take(&mut *harness.gateway.requests.lock().unwrap());
        assert_eq!(
            requests,
            [
                vec!["first://4", "first://5", "first://6", "first://7"],
                vec!["first://8", SERIES],
                vec!["other://2", "other://4", "other://6"],
            ]
        );
        let matches = run.writes.iter().map(|write| {
            let write = &write.document;
            let source = write.contributors.first().unwrap();
            let reference = source.matched_via.as_deref().unwrap();
            (write.item_key.as_str(), reference)
        });
        assert_eq!(
            matches.collect::<BTreeMap<_, _>>(),
            BTreeMap::from([
                ("one", "first://series/1 :: episode(episode=1)"),
                ("other://2", "other://2"),
                ("other://4", "other://4"),
                ("other://6", "other://6"),
                ("other://8", "other://8"),
                ("first://9", "first://9"),
            ])
        );
        let store = &harness.service.store;
        let findings = store.findings(ADMIN_ID, Some(run.run.id), None).await;
        let groups = findings.unwrap().groups;
        let found = |kind| groups.iter().find(|group| group.kind == kind);
        assert!(found(FindingKind::IdentifierConflict).is_some());
        assert_eq!(found(FindingKind::LookupFailed).unwrap().count, 2);
    }
}
