use trakkin::models::catalog::Extent;

use super::*;

const BOOK: &str = "reader.private://instance-a/collection/57";
const COUNTER: &str = "tracker.private://instance-b/counter/42";

/// Contains what the test last put into each library.
#[derive(Default)]
struct Shelves(Mutex<BTreeMap<Uuid, ItemPage>>);

#[tonic::async_trait]
impl Gateway for Shelves {
    async fn list_items(
        &self,
        target: &LibraryTarget,
        _: Option<String>,
        _: u32,
    ) -> Result<ItemPage, Error> {
        Ok(self.0.lock().unwrap().remove(&target.id).unwrap())
    }

    async fn describe(&self, target: &LibraryTarget) -> Result<Profile, Error> {
        if target.id == DESTINATION {
            return Ok(Profile {
                identity_namespaces: ["tracker.private".into()].into(),
                capability_profiles: vec![capabilities(
                    "collection",
                    vec![capability(progress(), true)],
                )],
                maximum_writes: 1,
                ..Default::default()
            });
        }
        Ok(Profile {
            identity_namespaces: ["reader.private".into(), "library.private".into()].into(),
            capability_profiles: vec![capabilities(
                "sheet",
                vec![capability(Field::Completed, false)],
            )],
            ..Default::default()
        })
    }

    async fn lookup(&self, _: &LibraryTarget, _: Vec<String>) -> Result<Vec<Lookup>, Error> {
        Ok(Vec::new())
    }

    async fn get_items(
        &self,
        _: &LibraryTarget,
        keys: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, Error> {
        let absent = keys.into_iter().map(|key| (key, ItemResult::Absent));
        Ok(absent.collect())
    }

    async fn write_batch(
        &self,
        _: &LibraryTarget,
        _: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        unreachable!()
    }
}

fn sheet(number: u32) -> Item {
    Item {
        key: number.to_string(),
        title: format!("Sheet {number}"),
        capability_profile: "sheet".into(),
        addresses: vec![ContentAddress::Selection {
            selection: format!("{BOOK} :: sheet(order=published, sheet={number})"),
        }],
        state: Some(tracked(vec![value(
            Field::Completed,
            ItemValue::Flag(true),
        )])),
        ..Default::default()
    }
}

fn identified(number: u32, reference: &str) -> Item {
    let mut sheet = sheet(number);
    sheet.addresses.push(ContentAddress::reference(reference));
    sheet
}

fn counter() -> Item {
    Item {
        key: "42".into(),
        title: "Private study collection".into(),
        capability_profile: "collection".into(),
        addresses: vec![
            ContentAddress::reference(COUNTER),
            ContentAddress::counter(COUNTER, "step", "episode"),
        ],
        extents: vec![Extent {
            axis: "episode".into(),
            count: 10,
            complete: true,
        }],
        state: Some(tracked(vec![value(progress(), ItemValue::Count(0))])),
        ..Default::default()
    }
}

#[tokio::test]
async fn positions_known_only_to_private_servers_are_matched_through_a_mapping() {
    let harness = Harness::open(Shelves::default()).await;
    let service = &harness.service;
    catalog::seed_library(&harness.database.pool, SECOND_SOURCE).await;
    let scan = async |library, items: Vec<Item>, complete| {
        let page = ItemPage {
            items,
            cursor: None,
            complete,
        };
        harness.gateway.0.lock().unwrap().insert(library, page);
        sync::scan(&service.catalog, [library]).await;
    };
    let mut request = route([SOURCE, SECOND_SOURCE], [DESTINATION]);
    request.rules.derive_status = false;
    let preview = async || {
        let preview = service.preview_sync(ADMIN_ID, &request).await;
        preview.unwrap()
    };
    let sheets = |numbers: &[u32]| numbers.iter().copied().map(sheet).collect::<Vec<_>>();
    scan(SOURCE, sheets(&[1, 2, 4, 5, 6, 8]), true).await;
    scan(SECOND_SOURCE, sheets(&[5, 8, 9, 10]), true).await;
    scan(DESTINATION, vec![counter()], true).await;
    scan(SOURCE, sheets(&[1]), false).await;
    let items = service.catalog.store.items(ADMIN_ID, &[SOURCE]).await;
    assert_eq!(items.unwrap().len(), 6);

    let store = &service.preview.mappings;
    let mapping =
        format!("{BOOK} :: sheet(order=published, sheet=1..10) <=> {COUNTER} :: step(step=1..10)");
    let saved = mappings::save(store, mapping).await;
    let writes = preview().await.writes;
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].fields[0].value, Some(ItemValue::Count(2)));
    scan(SOURCE, sheets(&[1, 2, 3, 4, 6, 7, 8]), true).await;
    let writes = preview().await.writes;
    assert_eq!(writes[0].fields[0].value, Some(ItemValue::Count(10)));
    let state = store.state().await.unwrap();
    assert_eq!(state.evaluation_revision, saved.evaluation_revision);

    // An identifier can contradict the position or be in two places at once.
    let other = "library.private://different-sheet";
    let mapping = format!("{other} <=> {BOOK} :: sheet(order=published, sheet=9)");
    mappings::save(store, mapping).await;
    let shared = "library.private://shared-id";
    for (first, second, conflicts) in [
        (identified(2, other), sheet(9), &[SOURCE][..]),
        (
            identified(2, shared),
            identified(9, shared),
            &[SOURCE, SECOND_SOURCE],
        ),
    ] {
        scan(SOURCE, vec![sheet(1), first], true).await;
        scan(SECOND_SOURCE, vec![second], true).await;
        let preview = preview().await;
        // Only the first sheet counts.
        let fields = &preview.writes[0].fields;
        assert_eq!(fields[0].value, Some(ItemValue::Count(1)));
        for library in conflicts {
            let mut findings = preview.findings.summaries();
            assert!(findings.any(|finding| {
                finding.kind == FindingKind::MappingDiagnostic
                    && finding.library_id == Some(*library)
            }));
        }
    }
}
