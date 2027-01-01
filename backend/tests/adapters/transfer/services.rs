use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use serde_json::{Value, json};
use trakkin_provider_sdk::control::model::{ConfigurationValue, ScalarValue};
use url::form_urlencoded;
use wiremock::{
    Mock, MockServer, Request, Respond, ResponseTemplate,
    matchers::{body_json, body_partial_json, method, path, query_param},
};

pub(super) const EPISODES: u32 = 12;

/// A mocked service and what a connection to it needs.
pub(super) struct Service {
    pub(super) provider: &'static str,
    pub(super) library: &'static str,
    pub(super) settings: Vec<ConfigurationValue>,
    pub(super) secrets: &'static [&'static str],
    pub(super) server: MockServer,
    /// How many episodes the service has seen.
    pub(super) progress: Arc<AtomicU32>,
}

fn answer(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

async fn get(server: &MockServer, route: &str, response: impl Respond + 'static) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(response)
        .mount(server)
        .await;
}

/// A server with one episode of a show that has an identifier of another database.
pub(super) async fn plex(identifier: &str, played: bool) -> Service {
    let server = MockServer::start().await;
    let progress = Arc::new(AtomicU32::new(u32::from(played)));
    for (route, body) in [
        ("/api/v2/user", json!({ "id": 7, "username": "Member" })),
        (
            "/api/v2/resources",
            json!([{
                "name": "Example",
                "provides": "server",
                "clientIdentifier": "example",
                "accessToken": "fixture",
                "owned": false,
                "connections": []
            }]),
        ),
    ] {
        get(&server, route, answer(body)).await;
    }
    let identity = json!({ "machineIdentifier": "example", "friendlyName": "Example" });
    let section = json!({
        "key": "1",
        "title": "Shows",
        "type": "show",
        "agent": "tv.plex.agents.series"
    });
    let ordering = if identifier.starts_with("tmdb") {
        "tmdbAiring"
    } else {
        "aired"
    };
    let ordering = json!({ "id": "showOrdering", "value": ordering });
    for (route, body) in [
        ("/", identity.clone()),
        ("/identity", identity),
        ("/library/sections/all", json!({ "Directory": [section] })),
        (
            "/library/sections/1/prefs",
            json!({ "Setting": [ordering] }),
        ),
    ] {
        get(&server, route, answer(json!({ "MediaContainer": body }))).await;
    }
    let show = json!({
        "ratingKey": "11",
        "librarySectionID": 1,
        "type": "show",
        "title": "Show",
        "guid": "plex://show/one",
        "Guid": [{ "id": identifier }]
    });
    let episode = json!({
        "ratingKey": "21",
        "librarySectionID": 1,
        "type": "episode",
        "title": "First",
        "guid": "plex://episode/one",
        "parentRatingKey": "10",
        "grandparentRatingKey": "11",
        "parentIndex": 1,
        "index": 1
    });
    for (kind, item) in [("2", Some(show)), ("3", None), ("4", Some(episode))] {
        let route = item.as_ref().map(|item| {
            let key = item["ratingKey"].as_str().unwrap();
            format!("/library/metadata/{key}")
        });
        let progress = progress.clone();
        let metadata = move |_: &Request| {
            let mut items = Vec::from_iter(item.clone());
            for item in &mut items {
                item["viewCount"] = progress.load(Ordering::SeqCst).into();
                item["lastViewedAt"] = 1_750_000_000.into();
            }
            answer(json!({ "MediaContainer": {
                "librarySectionID": 1,
                "totalSize": items.len(),
                "Metadata": items
            } }))
        };
        Mock::given(method("GET"))
            .and(path("/library/sections/1/all"))
            .and(query_param("type", kind))
            .respond_with(metadata.clone())
            .mount(&server)
            .await;
        if let Some(route) = route {
            get(&server, &route, metadata).await;
        }
    }
    let seen = progress.clone();
    Mock::given(path("/:/scrobble"))
        .and(query_param("key", "21"))
        .respond_with(move |_: &Request| {
            assert_eq!(seen.swap(1, Ordering::SeqCst), 0);
            ResponseTemplate::new(200)
        })
        .expect(u64::from(!played))
        .mount(&server)
        .await;
    Service {
        provider: "dev.trakkin.plex",
        library: "library:1",
        settings: vec![ConfigurationValue {
            key: "server_url".into(),
            value: ScalarValue::Text(server.uri()),
        }],
        secrets: &["token"],
        server,
        progress,
    }
}

/// An account that may have seen the second episode of a release, which is the first of its season.
pub(super) async fn simkl(played: bool) -> Service {
    let server = MockServer::start().await;
    let progress = Arc::new(AtomicU32::new(u32::from(played)));
    let title = json!({
        "type": "anime",
        "anime_type": "tv",
        "title": "Second release",
        "ids": { "simkl": 18, "tvdb": "88" }
    });
    for (route, body) in [
        (
            "/users/settings",
            json!({ "user": { "name": "Alex" }, "account": { "id": 20 } }),
        ),
        (
            "/search/id",
            json!([{ "type": "anime", "ids": { "simkl": 18 } }]),
        ),
        ("/anime/18", title.clone()),
        (
            "/anime/episodes/18",
            json!([
                { "episode": 1, "aired": true, "tvdb": { "season": 0, "episode": 1 } },
                { "episode": 2, "aired": true, "tvdb": { "season": 1, "episode": 1 } }
            ]),
        ),
    ] {
        get(&server, route, answer(body)).await;
    }
    let seen = progress.clone();
    let activities = move |_: &Request| {
        let day = 1 + seen.load(Ordering::SeqCst);
        let date = format!("2026-06-0{day}T00:00:00Z");
        answer(json!({ "all": date, "anime": { "watching": date } }))
    };
    get(&server, "/sync/activities", activities).await;
    let episode = json!({ "number": 2, "watched_at": "2025-06-15T15:06:40Z" });
    let (seen, watched) = (progress.clone(), episode.clone());
    let items = move |_: &Request| {
        let item = json!({
            "show": title,
            "anime_type": "tv",
            "status": "watching",
            "user_rating": null,
            "watched_episodes_count": 1,
            "seasons": [{ "number": 1, "episodes": [watched] }]
        });
        let items = (seen.load(Ordering::SeqCst) == 1).then_some(item);
        answer(json!({ "anime": Vec::from_iter(items) }))
    };
    get(&server, "/sync/all-items/anime", items).await;
    let seen = progress.clone();
    Mock::given(method("POST"))
        .and(path("/sync/history"))
        .and(body_json(
            json!({ "anime": [{ "ids": { "simkl": 18 }, "episodes": [episode] }] }),
        ))
        .respond_with(move |_: &Request| {
            seen.store(1, Ordering::SeqCst);
            ResponseTemplate::new(201).set_body_json(json!({ "not_found": {} }))
        })
        .expect(u64::from(!played))
        .mount(&server)
        .await;
    Service {
        provider: "dev.trakkin.simkl",
        library: "anime:20",
        settings: Vec::new(),
        secrets: &["access_token", "refresh_token"],
        server,
        progress,
    }
}

pub(super) async fn anilist(progress: u32, repeating: bool) -> Service {
    let server = MockServer::start().await;
    let progress = Arc::new(AtomicU32::new(progress));
    let media = json!({
        "id": 16021,
        "type": "ANIME",
        "status": "FINISHED",
        "episodes": EPISODES,
        "title": { "userPreferred": "Show" }
    });
    let seen = progress.clone();
    let entry = move || {
        json!({
            "id": 10,
            "userId": 20,
            "mediaId": 16021,
            "status": if repeating { "REPEATING" } else { "CURRENT" },
            "progress": seen.load(Ordering::SeqCst),
            "repeat": 0
        })
    };
    let seen = progress.clone();
    let operation = |name| {
        let operation = json!({ "operationName": name });
        Mock::given(method("POST")).and(body_partial_json(operation))
    };
    let data = |data: Value| answer(json!({ "data": data }));
    operation("ViewerIdentity")
        .respond_with(data(json!({ "Viewer": { "id": 20, "name": "Owner" } })))
        .mount(&server)
        .await;
    let (listed, item) = (entry.clone(), media.clone());
    operation("LibraryPage")
        .respond_with(move |_: &Request| {
            let mut entry = listed();
            entry["media"] = item.clone();
            data(json!({ "MediaListCollection": {
                "hasNextChunk": false,
                "lists": [{ "entries": [entry] }]
            } }))
        })
        .mount(&server)
        .await;
    let listed = entry.clone();
    operation("ResolveMedia")
        .respond_with(move |_: &Request| {
            let mut media = media.clone();
            media["mediaListEntry"] = listed();
            data(json!({ "Media": media }))
        })
        .mount(&server)
        .await;
    let update = json!({ "variables": { "id": 10, "progress": 1, "status": "CURRENT" } });
    operation("SaveState")
        .and(body_partial_json(update))
        .respond_with(move |_: &Request| {
            assert_eq!(seen.swap(1, Ordering::SeqCst), 0);
            data(json!({ "SaveMediaListEntry": entry() }))
        })
        .expect(u64::from(!repeating))
        .mount(&server)
        .await;
    Service {
        provider: "dev.trakkin.anilist",
        library: "anime:20",
        settings: Vec::new(),
        secrets: &["access_token"],
        server,
        progress,
    }
}

/// An account that has seen nothing yet or everything, in which case it starts again.
pub(super) async fn myanimelist(progress: u32) -> Service {
    let server = MockServer::start().await;
    let repeating = progress == EPISODES;
    let progress = Arc::new(AtomicU32::new(progress));
    let media = json!({
        "id": 16021,
        "title": "Show",
        "status": "finished_airing",
        "num_episodes": EPISODES
    });
    let seen = progress.clone();
    let entry = move || {
        let progress = seen.load(Ordering::SeqCst);
        json!({
            "status": if repeating { "completed" } else { "watching" },
            "num_episodes_watched": progress,
            "num_times_rewatched": 0,
            "is_rewatching": repeating && progress < EPISODES
        })
    };
    let user = answer(json!({ "id": 20, "name": "Owner" }));
    get(&server, "/v2/users/@me", user).await;
    let (listed, item) = (entry.clone(), media.clone());
    let list = move |_: &Request| {
        let entry = json!({ "node": item, "list_status": listed() });
        answer(json!({ "data": [entry], "paging": {} }))
    };
    get(&server, "/v2/users/@me/animelist", list).await;
    let listed = entry.clone();
    let details = move |_: &Request| {
        let mut media = media.clone();
        media["my_list_status"] = listed();
        answer(media)
    };
    get(&server, "/v2/anime/16021", details).await;
    let seen = progress.clone();
    Mock::given(method("PUT"))
        .and(path("/v2/anime/16021/my_list_status"))
        .respond_with(move |request: &Request| {
            let fields = form_urlencoded::parse(&request.body).into_owned();
            let fields = fields.collect::<BTreeMap<_, _>>();
            assert_eq!(fields["num_watched_episodes"], "1");
            if repeating {
                assert_eq!(fields["status"], "completed");
                assert_eq!(fields["is_rewatching"], "true");
            } else {
                assert_eq!(fields.len(), 1);
            }
            seen.store(1, Ordering::SeqCst);
            answer(entry())
        })
        .expect(1)
        .mount(&server)
        .await;
    Service {
        provider: "dev.trakkin.myanimelist",
        library: "anime:20",
        settings: Vec::new(),
        secrets: &["access_token"],
        server,
        progress,
    }
}
