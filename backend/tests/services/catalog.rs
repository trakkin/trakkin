use serde_json::json;
use trakkin::{
    adapters::provider::library::Events,
    models::{
        auth::ADMIN_ID,
        catalog::{
            ContentAddress, Event, EventKind, Field, Item, ItemValue, MetadataField, Moment,
        },
    },
    storage::catalog::{Browse, CatalogError, CatalogStore, ScanStatus},
};
use trakkin_provider_sdk::common::ScalarValue;
use uuid::Uuid;

use crate::support::{
    builders::{tracked, value},
    catalog::{self, Chip, DESTINATION, SOURCE, filter_query},
};

fn book(number: u32) -> Item {
    Item {
        key: number.to_string(),
        title: format!("Book {number}"),
        order: vec![number.into()],
        state: Some(tracked(vec![value(
            Field::Completed,
            ItemValue::Flag(true),
        )])),
        ..Default::default()
    }
}

fn metadata<const N: usize>(label: &str, values: [ScalarValue; N]) -> MetadataField {
    MetadataField {
        label: label.into(),
        values: values.into(),
    }
}

fn text(text: &str) -> ScalarValue {
    ScalarValue::Text(text.into())
}

/// Returns the keys of the matching items.
async fn matches(store: &CatalogStore, search: Option<&str>, filter: &str) -> String {
    let query = Browse {
        parent: None,
        descendants: true,
        search: search.map(String::from),
        filter: Some(filter.into()),
        limit: None,
        cursor: None,
    };
    let page = store.browse(ADMIN_ID, SOURCE, query).await;
    let entries = page.unwrap_or_else(|error| panic!("{filter}: {error}"));
    let entries = entries.entries.into_iter();
    entries.map(|entry| entry.item.key).collect()
}

#[tokio::test]
async fn children_are_paged_with_the_ancestors_from_their_own_library() {
    let database = catalog::seeded_database().await;
    let store = CatalogStore::new(database.pool.clone());
    let target = store.target(SOURCE).await.unwrap();
    let other = store.target(DESTINATION).await.unwrap();
    let mut unrelated = book(1);
    unrelated.title = "Another library".into();
    store.record(&other, &unrelated).await.unwrap();
    store.queue(ADMIN_ID, SOURCE).await.unwrap();
    let scan = store.claim().await.unwrap().unwrap();
    let items = (1..=103).map(|number| Item {
        parent: match number {
            1 => None,
            2 => Some("1".into()),
            _ => Some("2".into()),
        },
        ..book(number)
    });
    let items = items.collect::<Vec<_>>();
    let complete = Some(ScanStatus::Complete);
    let saved = store.put_page(&target, scan.id, &items, &[], complete);
    saved.await.unwrap();

    let children: Chip = ("parentKey", "eq", &["2"]);
    let browse = |filter: &[Chip], cursor| {
        let query = Browse {
            parent: Some("2".into()),
            descendants: true,
            search: None,
            filter: Some(filter_query("all", filter)),
            limit: Some(100),
            cursor,
        };
        store.browse(ADMIN_ID, SOURCE, query)
    };
    let filter = [children, ("completed", "eq", &["true"])];
    let first = browse(&filter, None).await.unwrap();
    assert_eq!(first.entries.len(), 100);
    let other_filter = browse(&[children], first.next_cursor.clone()).await;
    assert!(matches!(other_filter, Err(CatalogError::Invalid(_))));
    let last = browse(&filter, first.next_cursor).await.unwrap();
    assert_eq!(last.entries.len(), 1);
    assert!(last.next_cursor.is_none());
    for (number, entry) in (3..).zip(first.entries.iter().chain(&last.entries)) {
        assert_eq!(entry.item.key, number.to_string());
        let ancestors = entry.ancestors.iter();
        let titles = ancestors.map(|ancestor| ancestor.title.as_str());
        assert!(titles.eq(["Book 1", "Book 2"]));
    }
}

#[tokio::test]
async fn filters_follow_the_fields_and_types_in_the_library() {
    let database = catalog::seeded_database().await;
    let store = CatalogStore::new(database.pool.clone());
    let target = store.target(SOURCE).await.unwrap();
    let mut item = book(1);
    item.metadata.extend([
        (
            "year".into(),
            metadata("Release year", [ScalarValue::Integer(2023)]),
        ),
        (
            "media.format".into(),
            metadata("Format", [text("Special"), text("Movie")]),
        ),
        (
            "original".into(),
            metadata("Original", [ScalarValue::Boolean(false)]),
        ),
        (
            "price".into(),
            metadata(
                "Price",
                [ScalarValue::Decimal("1.0000000000000000001".into())],
            ),
        ),
    ]);
    let chapter = Field::Progress {
        axis: "chapter".into(),
    };
    item.state.as_mut().unwrap().fields.extend([
        value(Field::Started, ItemValue::Instant(0)),
        value(Field::Rating, ItemValue::Rating("8.75".into())),
        value(chapter, ItemValue::Count(4)),
    ]);
    let mut other = book(2);
    let year = metadata("Year code", [text("2023")]);
    other.metadata.insert("year".into(), year);
    for item in [&item, &other] {
        store.record(&target, item).await.unwrap();
    }

    let filters = async |library| store.filters(ADMIN_ID, library).await.unwrap();
    let available = filters(SOURCE).await;
    for name in ["kind", "year", "capabilityProfile"] {
        assert!(!available.iter().any(|field| field.name == name));
    }
    assert!(available.iter().any(|field| field.name == "text:year"));
    let mut years = available.iter();
    let year = years.find(|field| field.name == "integer:year").unwrap();
    assert_eq!(year.label, "Release year");
    let operators = year.operators.iter().map(|operator| json!(operator.name));
    assert!(operators.eq(["eq", "ne", "ge", "le", "bt", "il", "ni", "nl", "nn"]));
    let mut unrelated = filters(DESTINATION).await.into_iter();
    assert!(!unrelated.any(|field| field.name.contains(':')));
    assert!(store.filters(Uuid::new_v4(), SOURCE).await.is_err());

    let all: &[&[Chip]] = &[
        &[("key", "eq", &["1"]), ("parentKey", "nl", &[])],
        &[
            ("key", "il", &["1", "42"]),
            ("hasChildren", "eq", &["false"]),
        ],
        &[("rating", "nn", &[])],
        &[("rating", "il", &["7", "8.75"])],
        &[("progress:chapter", "eq", &["4"])],
        &[("started", "eq", &["1970-01-01"])],
        &[("started", "ni", &["1990-01-01", "2001-01-01"])],
        &[("integer:year", "eq", &["2023"])],
        &[("integer:year", "il", &["2018", "2023"])],
        &[("text:media.format", "ct", &["mov"])],
        &[("boolean:original", "eq", &["false"])],
        &[("decimal:price", "eq", &["1.0000000000000000001"])],
        &[("decimal:price", "ni", &["1", "2.50"])],
        &[("text:year", "nl", &[])],
        &[
            ("rating", "gt", &["8.7"]),
            ("integer:year", "bt", &["2020", "2025"]),
        ],
        &[
            ("integer:year", "ge", &["2020"]),
            ("text:media.format", "eq", &["Movie"]),
        ],
    ];
    for chips in all {
        let filter = filter_query("all", chips);
        assert_eq!(matches(&store, None, &filter).await, "1", "{filter}");
    }
    let chips: &[Chip] = &[("integer:year", "nn", &[]), ("completed", "eq", &["false"])];
    assert_eq!(
        matches(&store, None, &filter_query("any", chips)).await,
        "1"
    );
    let watched: &[Chip] = &[("completed", "eq", &["true"])];
    for (search, chips, expected) in [
        ("book", watched, "12"),
        ("Book 1", watched, "1"),
        ("Book %", watched, ""),
        ("", &[("hasChildren", "ne", &["false"])], ""),
    ] {
        let filter = filter_query("all", chips);
        let found = matches(&store, Some(search), &filter).await;
        assert_eq!(found, expected, "{search} {filter}");
    }

    item.state.as_mut().unwrap().tracked = false;
    store.record(&target, &item).await.unwrap();
    let remaining = filters(SOURCE).await.into_iter();
    let remaining = remaining.filter(|field| field.name.contains(':'));
    assert!(remaining.map(|field| field.name).eq(["text:year"]));
}

#[tokio::test]
async fn patterns_and_lists_match_whole_values() {
    let database = catalog::seeded_database().await;
    let store = CatalogStore::new(database.pool.clone());
    let target = store.target(SOURCE).await.unwrap();
    let genres = [
        metadata("Genres", [text("Drama"), text("Science Fiction")]),
        metadata("Genres", [text("Comedy")]),
    ];
    let mut genres = genres.into_iter();
    for (number, title, references) in [
        (
            1,
            "100%_été?",
            &["film.example://abc/1", "other.example://A"][..],
        ),
        (2, "1000-éto!", &["film.example://abc/2"]),
        (3, "100%_été*", &[]),
    ] {
        let references = references.iter().copied();
        let item = Item {
            title: title.into(),
            addresses: references.map(ContentAddress::reference).collect(),
            metadata: genres
                .next()
                .map(|genres| ("genres".into(), genres))
                .into_iter()
                .collect(),
            ..book(number)
        };
        store.record(&target, &item).await.unwrap();
    }
    let cases: &[(Chip, &str)] = &[
        (("title", "ol", &["100%_?t??"]), "13"),
        (("title", "ol", &[r"*\?"]), "1"),
        (("title", "ol", &[r"*\*"]), "3"),
        (("title", "ct", &["*"]), "3"),
        (("title", "ne", &["1000-\u{c9}TO!"]), "13"),
        (("key", "il", &["1", "3"]), "13"),
        (("key", "ol", &["??"]), ""),
        (("reference", "eq", &["film.example"]), ""),
        (("reference", "eq", &["film.example://abc/1"]), "1"),
        (("reference", "eq", &["other.example://a"]), ""),
        (("reference", "ne", &["other.example://A"]), "2"),
        (("reference", "ct", &["abc/"]), "12"),
        (("reference", "ol", &["other.example://*"]), "1"),
        (("reference", "ol", &["*/2"]), "2"),
        (("reference", "ol", &["film.example://*/?"]), "12"),
        (("reference", "ol", &["*1*other*"]), ""),
        (
            (
                "reference",
                "il",
                &["other.example://A", "film.example://abc/2"],
            ),
            "12",
        ),
        (("reference", "ni", &["other.example://A", "missing"]), "2"),
        (("reference", "nl", &[]), "3"),
        (("reference", "nn", &[]), "12"),
        (("text:genres", "ne", &["drama"]), "2"),
        (("text:genres", "ol", &["sci*"]), "1"),
        (("text:genres", "ol", &["*tion"]), "1"),
        (("text:genres", "ol", &["sci*?ion"]), "1"),
        (("text:genres", "il", &["action", "DRAMA"]), "1"),
        (("text:genres", "ni", &["action", "DRAMA"]), "2"),
        (("text:genres", "nl", &[]), "3"),
    ];
    for (chip, expected) in cases {
        let filter = filter_query("all", &[*chip]);
        assert_eq!(matches(&store, None, &filter).await, *expected, "{filter}");
    }
}

#[tokio::test]
async fn later_history_pages_can_correct_add_and_delete_plays() {
    let database = catalog::seeded_database().await;
    let store = CatalogStore::new(database.pool.clone());
    let target = store.target(SOURCE).await.unwrap();
    let play = |id: &str, time| Event {
        id: Some(id.into()),
        item: Some("lecture".into()),
        references: Vec::new(),
        kind: EventKind::Completed,
        time: Moment::Instant(time),
        progress: None,
    };
    let page = |events, cursor: Option<&str>, replay_cursor: Option<&str>| Events {
        events,
        deleted_ids: Vec::new(),
        cursor: cursor.map(String::from),
        replay_cursor: replay_cursor.map(String::from),
    };
    let commit = |checkpoint, page| store.save_history_page(&target, checkpoint, page);
    let plays = async || {
        let page = store.events(ADMIN_ID, SOURCE, "lecture", None).await;
        page.unwrap().events
    };
    let checkpoint = store.history_cursor(&target).await.unwrap();
    let outdated = store.history_cursor(&target).await.unwrap();
    let first = page(vec![play("a", 1000), play("b", 1000)], Some("page-2"), None);
    let next = commit(checkpoint, first).await.unwrap();
    assert_eq!(next.cursor.as_deref(), Some("page-2"));
    let lost = commit(outdated, page(vec![play("lost", 300)], None, None)).await;
    assert!(lost.is_err());
    let original = plays().await;
    assert_eq!(original.len(), 2);
    let mut corrected = original.iter();
    let corrected = corrected.find(|play| play.event.id.as_deref() == Some("a"));
    let second = page(vec![play("late", 5)], None, Some("v1"));
    let next = commit(next, second).await.unwrap();
    assert_eq!(next.replay_cursor.as_deref(), Some("v1"));
    let replay = Events {
        deleted_ids: vec!["b".into()],
        ..page(vec![play("a", 100)], None, Some("v2"))
    };
    commit(next, replay).await.unwrap();
    let current = plays().await;
    assert_eq!(current.len(), 2);
    assert_eq!(current[0].id, corrected.unwrap().id);
    assert_eq!(current[0].event.time, Moment::Instant(100));
    assert_eq!(current[1].event.id.as_deref(), Some("late"));
}
