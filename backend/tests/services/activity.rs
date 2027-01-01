use std::slice;

use serde_json::json;
use trakkin::{
    models::{
        auth::ADMIN_ID,
        catalog::{
            Artwork, ContentAddress, Event, EventKind, Field, Item, ItemValue, Moment,
            ProgressCounter,
        },
    },
    storage::{
        activity::{Activity, ActivityEvidence, ActivityStore, TimelineFilter},
        catalog::{CatalogStore, ScanStatus},
    },
};
use uuid::Uuid;

use crate::support::{
    builders::{tracked, value},
    catalog,
    database::TestDatabase,
};

async fn events(activity: &ActivityStore, filter: TimelineFilter) -> Vec<Activity> {
    let page = activity.page(ADMIN_ID, filter, None, None, None).await;
    page.unwrap().events
}

async fn evidence(activity: &ActivityStore, event: &Activity) -> serde_json::Value {
    let detail = activity.detail(ADMIN_ID, event.id).await.unwrap();
    serde_json::to_value(detail.evidence.unwrap()).unwrap()["data"].take()
}

#[tokio::test]
async fn the_timeline_shows_the_series_poster_and_the_evidence_of_each_event() {
    let database = catalog::seeded_database().await;
    let catalog = CatalogStore::new(database.pool.clone());
    let activity = ActivityStore::new(database.pool.clone());
    sqlx::query("UPDATE provider_installations SET metadata = $1")
        .bind(json!({ "icon": "data:image/png;base64,iVBORw0KGgo=" }))
        .execute(&database.pool)
        .await
        .unwrap();
    let target = catalog.target(catalog::SOURCE).await.unwrap();
    let series = Item {
        key: "show".into(),
        capability_profile: "show".into(),
        title: "Northstar".into(),
        artwork: Artwork {
            portrait: Some("poster".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let episode = |watched| Item {
        key: "one".into(),
        parent: Some("show".into()),
        capability_profile: "episode".into(),
        title: "First light".into(),
        artwork: Artwork {
            landscape: Some("still".into()),
            ..Default::default()
        },
        state: Some(tracked(vec![value(
            Field::Completed,
            ItemValue::Flag(watched),
        )])),
        ..Default::default()
    };
    let scan = catalog.queue(ADMIN_ID, target.id).await.unwrap();
    catalog.claim().await.unwrap().unwrap();
    let page = [series.clone(), episode(false)];
    let complete = Some(ScanStatus::Complete);
    let saved = catalog.put_page(&target, scan.id, &page, &[], complete);
    saved.await.unwrap();
    catalog.record(&target, &episode(true)).await.unwrap();
    let finished = Event {
        id: Some("play-42".into()),
        item: Some("one".into()),
        references: Vec::new(),
        kind: EventKind::Completed,
        time: Moment::Instant(1_765_005_000_000),
        progress: None,
    };
    let recorded = catalog.record_events(&target, slice::from_ref(&finished));
    recorded.await.unwrap();

    let event = events(&activity, TimelineFilter::Highlights)
        .await
        .remove(0);
    assert_eq!(event.library_name.as_deref(), Some("Source"));
    assert_eq!(event.title, "First light");
    assert_eq!(event.provider_id.as_deref(), Some(catalog::PROVIDER));
    assert!(event.provider_icon);
    assert_eq!(event.artwork_item_key.as_deref(), Some("show"));
    assert_eq!(event.artwork, series.artwork);
    let mut without_poster = series;
    without_poster.artwork = Artwork {
        landscape: Some("backdrop".into()),
        ..Default::default()
    };
    catalog.record(&target, &without_poster).await.unwrap();
    let detail = activity.detail(ADMIN_ID, event.id).await.unwrap();
    assert_eq!(detail.event.artwork_item_key.as_deref(), Some("one"));
    assert_eq!(detail.event.artwork, episode(true).artwork);
    assert!(
        matches!(detail.evidence, Some(ActivityEvidence::Event(ref event)) if event == &finished)
    );
    assert!(activity.detail(Uuid::new_v4(), event.id).await.is_err());

    let events = events(&activity, TimelineFilter::All).await;
    let find = |kind| events.iter().find(|event| event.kind == kind).unwrap();
    let change = evidence(&activity, find("change")).await;
    let field = &change["fields"][0];
    assert_eq!(field["before"]["value"]["value"], false);
    assert_eq!(field["after"]["value"]["value"], true);
    assert_eq!(evidence(&activity, find("scan")).await["itemCount"], 2);
}

#[tokio::test]
async fn progress_changes_keep_the_units_of_each_observation() {
    let database = catalog::seeded_database().await;
    let catalog = CatalogStore::new(database.pool.clone());
    let activity = ActivityStore::new(database.pool.clone());
    let target = catalog.target(catalog::SOURCE).await.unwrap();
    for (scale, ticks) in [(2_u32, 1), (3, 1), (4, 3)] {
        let position = Field::Progress {
            axis: "position".into(),
        };
        let observation = Item {
            key: "one".into(),
            title: "First light".into(),
            capability_profile: "episode".into(),
            addresses: vec![ContentAddress::Counter(ProgressCounter {
                reference: "example://one".into(),
                field: "position".into(),
                axis: "episode".into(),
                ticks_per_unit: scale.try_into().unwrap(),
            })],
            state: Some(tracked(vec![value(position, ItemValue::Count(ticks))])),
            ..Default::default()
        };
        catalog.record(&target, &observation).await.unwrap();
    }
    let events = events(&activity, TimelineFilter::All).await;
    let change = evidence(&activity, &events[1]).await;
    let field = &change["fields"][0];
    assert_eq!(field["beforeCounter"]["ticksPerUnit"], 2);
    assert_eq!(field["afterCounter"]["ticksPerUnit"], 3);
}

#[tokio::test]
async fn the_timeline_limits_the_dates_before_paging() {
    let database = TestDatabase::create().await;
    sqlx::query(
        r#"
INSERT INTO activity (user_id, kind, status, title, occurred_at)
SELECT
    $1 AS user_id,
    'change' AS kind,
    'observed' AS status,
    'Library' AS title,
    to_timestamp(n) AS occurred_at
FROM generate_series(0, 53) AS n
"#,
    )
    .bind(ADMIN_ID)
    .execute(&database.pool)
    .await
    .unwrap();
    let activity = ActivityStore::new(database.pool.clone());
    let page = |cursor, from, to| {
        activity.page(ADMIN_ID, TimelineFilter::Incoming, cursor, Some(from), to)
    };
    let first = page(None, 1000, Some(52000)).await.unwrap();
    assert_eq!(first.events.len(), 50);
    assert_eq!(first.events[0].occurred_at, 51000);
    let last = page(first.next_cursor, 1000, Some(52000)).await.unwrap();
    assert_eq!(last.events.len(), 1);
    assert_eq!(last.events[0].occurred_at, 1000);
    assert!(last.next_cursor.is_none());
    assert!(page(None, 2, Some(1)).await.is_err());
}
