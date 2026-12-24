#![cfg(feature = "embedded-database")]

#[path = "../support/catalog.rs"]
mod support;

use std::collections::BTreeSet;

use trakkin::{
    models::{
        auth::OWNER_ID,
        catalog::{
            Artwork, ContentAddress, Event, EventKind, Field, FieldValue, Item, ItemValue, Moment,
            ProgressCounter, State,
        },
        sync::{Operation, WriteEffects, WriteOrigin},
    },
    services::sync::{ProposedWrite, Selection, edit_evidence},
    storage::{
        activity::{ActivityEvidence, ActivityStore, TimelineFilter},
        catalog::{CatalogStore, ScanStatus},
        database::DatabaseRuntime,
        sync::SyncStore,
    },
};
use uuid::Uuid;

#[tokio::test]
async fn timeline_resolves_the_show_poster_and_returns_scoped_event_and_change_evidence() {
    let (_directory, database) = support::seeded_database().await;
    let pool = database.pool();
    let catalog = CatalogStore::new(pool.clone());
    let activity = ActivityStore::new(pool.clone());
    sqlx::query("UPDATE provider_installations SET metadata = $1")
        .bind(serde_json::json!({"icon": "data:image/png;base64,iVBORw0KGgo="}))
        .execute(&pool)
        .await
        .unwrap();
    let target = catalog.target(support::SOURCE).await.unwrap();
    let show = Item {
        key: "show".into(),
        capability_profile: "show".into(),
        title: "Northstar".into(),
        artwork: Artwork {
            portrait: Some("poster".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let episode = Item {
        key: "one".into(),
        parent: Some(show.key.clone()),
        capability_profile: "episode".into(),
        title: "First light".into(),
        artwork: Artwork {
            landscape: Some("still".into()),
            ..Default::default()
        },
        state: Some(State {
            tracked: true,
            revision: None,
            fields: vec![FieldValue {
                field: Field::Completed,
                value: Some(ItemValue::Flag(false)),
                changed_at: None,
            }],
        }),
        ..Default::default()
    };
    let scan = catalog.queue(OWNER_ID, target.id).await.unwrap();
    catalog.claim().await.unwrap().unwrap();
    catalog
        .put_page(
            &target,
            scan.id,
            &[show.clone(), episode.clone()],
            &[],
            Some(ScanStatus::Complete),
        )
        .await
        .unwrap();
    let mut watched = episode.clone();
    watched.state.as_mut().unwrap().fields[0].value = Some(ItemValue::Flag(true));
    catalog.record(&target, &watched).await.unwrap();
    let finished = Event {
        id: Some("play-42".into()),
        item: Some(episode.key.clone()),
        references: Vec::new(),
        kind: EventKind::Completed,
        time: Moment::Instant(1_765_005_000_000),
        progress: None,
    };
    catalog
        .record_events(&target, std::slice::from_ref(&finished))
        .await
        .unwrap();
    let page = activity
        .page(OWNER_ID, TimelineFilter::Highlights, None, None, None)
        .await
        .unwrap();
    let event = page.events.first().unwrap();
    assert_eq!(event.source_name.as_deref(), Some("Source"));
    assert_eq!(event.title, "First light");
    assert_eq!(event.provider_id.as_deref(), Some(support::PROVIDER));
    assert!(event.provider_icon);
    assert_eq!(event.artwork_item_key.as_deref(), Some("show"));
    assert_eq!(event.artwork, show.artwork);
    let without_poster = Item {
        artwork: Artwork {
            landscape: Some("backdrop".into()),
            ..Default::default()
        },
        ..show.clone()
    };
    catalog.record(&target, &without_poster).await.unwrap();
    let detail = activity.detail(OWNER_ID, event.id).await.unwrap();
    assert_eq!(detail.event.artwork_item_key.as_deref(), Some("one"));
    assert_eq!(detail.event.artwork, episode.artwork);
    let detail = activity.detail(OWNER_ID, event.id).await.unwrap();
    assert!(
        matches!(detail.evidence, Some(ActivityEvidence::Event(ref event)) if event == &finished)
    );
    assert!(activity.detail(Uuid::new_v4(), event.id).await.is_err());
    let events = activity
        .page(OWNER_ID, TimelineFilter::All, None, None, None)
        .await
        .unwrap()
        .events;
    let change = events.iter().find(|event| event.kind == "change").unwrap();
    let change = activity
        .detail(OWNER_ID, change.id)
        .await
        .unwrap()
        .evidence
        .unwrap();
    let evidence = serde_json::to_value(change).unwrap();
    assert_eq!(
        evidence["data"]["fields"][0]["before"]["value"]["value"],
        false
    );
    assert_eq!(
        evidence["data"]["fields"][0]["after"]["value"]["value"],
        true
    );
    let scan_event = events.iter().find(|event| event.kind == "scan").unwrap();
    let evidence = activity
        .detail(OWNER_ID, scan_event.id)
        .await
        .unwrap()
        .evidence
        .unwrap();
    assert_eq!(
        serde_json::to_value(evidence).unwrap()["data"]["itemCount"],
        2
    );
    let run = SyncStore::new(pool)
        .create_edit(
            OWNER_ID,
            ProposedWrite {
                mutation: None,
                interpretation: episode.interpretation(),
                derived_status: false,
                references: episode.address_roots(),
                destination: target.id,
                item_key: episode.key,
                title: episode.title,
                progress_counters: Vec::new(),
                fields: watched.state.unwrap().fields,
                events: Vec::new(),
                contributors: BTreeSet::new(),
                before: episode.state.unwrap().fields,
                removal_source: None,
                guard_revision: None,
                operation: Operation::Update,
                origin: WriteOrigin::Edit,
                effects: WriteEffects {
                    channels: BTreeSet::from([Selection::Progress]),
                    all_lists: false,
                },
                locks: Vec::new(),
            },
            edit_evidence(&catalog, OWNER_ID, target.id).await.unwrap(),
        )
        .await
        .unwrap();
    let page = activity
        .page(OWNER_ID, TimelineFilter::All, None, None, None)
        .await
        .unwrap();
    let run_event = page
        .events
        .iter()
        .find(|event| event.run_id == Some(run.run.id))
        .unwrap();
    let evidence = activity
        .detail(OWNER_ID, run_event.id)
        .await
        .unwrap()
        .evidence
        .unwrap();
    let evidence = serde_json::to_value(evidence).unwrap();
    assert_eq!(evidence["data"]["writes"]["queued"], 1);
    assert_eq!(evidence["data"]["trigger"], "edit");
}

#[tokio::test]
async fn progress_changes_retain_the_units_of_each_observation() {
    let (_directory, database) = support::seeded_database().await;
    let catalog = CatalogStore::new(database.pool());
    let activity = ActivityStore::new(database.pool());
    let target = catalog.target(support::SOURCE).await.unwrap();
    let observation = |scale: u32, ticks| Item {
        key: "one".into(),
        title: "First light".into(),
        capability_profile: "episode".into(),
        addresses: vec![ContentAddress::Counter(ProgressCounter {
            reference: "example://one".into(),
            field: "position".into(),
            axis: "episode".into(),
            ticks_per_unit: scale.try_into().unwrap(),
        })],
        state: Some(State {
            tracked: true,
            fields: vec![FieldValue {
                field: Field::Progress {
                    axis: "position".into(),
                },
                value: Some(ItemValue::Count(ticks)),
                changed_at: None,
            }],
            ..Default::default()
        }),
        ..Default::default()
    };
    for (scale, ticks) in [(2, 1), (3, 1), (4, 3)] {
        catalog
            .record(&target, &observation(scale, ticks))
            .await
            .unwrap();
    }
    let page = activity
        .page(OWNER_ID, TimelineFilter::All, None, None, None)
        .await
        .unwrap();
    let change = activity.detail(OWNER_ID, page.events[1].id).await.unwrap();
    let evidence = serde_json::to_value(change.evidence).unwrap();
    let field = &evidence["data"]["fields"][0];
    assert_eq!(field["beforeCounter"]["ticksPerUnit"], 2);
    assert_eq!(field["afterCounter"]["ticksPerUnit"], 3);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn timeline_limits_the_date_range_before_paging() {
    let directory = tempfile::tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let pool = database.pool();
    sqlx::query(
        "INSERT INTO activity (user_id, kind, status, title, occurred_at)
SELECT
    $1 AS user_id,
    'change' AS kind,
    'observed' AS status,
    'Library' AS title,
    to_timestamp(n) AS occurred_at
FROM generate_series(0, 53) AS n
",
    )
    .bind(OWNER_ID)
    .execute(&pool)
    .await
    .unwrap();
    let activity = ActivityStore::new(pool);
    let page = |cursor| {
        activity.page(
            OWNER_ID,
            TimelineFilter::Incoming,
            cursor,
            Some(1000),
            Some(52000),
        )
    };
    let first = page(None).await.unwrap();
    assert_eq!(first.events.len(), 50);
    assert_eq!(first.events[0].occurred_at, 51000);
    let last = page(first.next_cursor).await.unwrap();
    assert_eq!(last.events.len(), 1);
    assert_eq!(last.events[0].occurred_at, 1000);
    assert!(last.next_cursor.is_none());
    assert!(
        activity
            .page(OWNER_ID, TimelineFilter::All, None, Some(2), Some(1))
            .await
            .is_err()
    );
}
