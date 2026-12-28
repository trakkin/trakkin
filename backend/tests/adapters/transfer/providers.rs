use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
};

use serde_json::json;
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::{io::AsyncWriteExt, net::UnixListener};
use trakkin::{
    adapters::{
        contract::AdapterSecret,
        provider::{AdapterProcess, AdapterProcessLauncher},
        sessions::ProcessSessionRegistry,
    },
    models::{
        auth::OWNER_ID,
        providers::{ProviderFuture, ProviderLaunchResolver, ProviderLaunchTarget},
    },
    services::connections::{ConnectionCoordinator, CreateConnection, discovery::DiscoveryWorker},
    storage::{
        connections::{ConnectionMasterKey, PostgresConnectionRepository},
        discovery::ConnectionDiscoveryStore,
    },
};
use trakkin_fixtures::{Entry, Options, Service};
use trakkin_provider_sdk::control::model::{ConfigurationValue, ScalarValue};
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_json, header, method, path, query_param},
};

use super::{Case, ListProvider};
use crate::support::launch;

pub(super) const PLEX: &str = "dev.trakkin.plex";
pub(super) const SIMKL: &str = "dev.trakkin.simkl";

#[derive(Clone)]
struct ResolverFixture(ProviderLaunchTarget);

impl ListProvider {
    pub(super) fn is_mutation(self, request: &wiremock::Request) -> bool {
        match self {
            Self::AniList => {
                request.body_json::<serde_json::Value>().unwrap()["operationName"] == "SaveState"
            }
            Self::MyAnimeList => request.method == "PUT",
        }
    }
}

impl ProviderLaunchResolver for ResolverFixture {
    fn resolve_provider(&self, id: &str) -> ProviderFuture<'_, ProviderLaunchTarget> {
        assert_eq!(self.0.provider_id, id);
        Box::pin(async { Ok(self.0.clone()) })
    }
}

impl Case {
    pub(super) fn gap(self) -> bool {
        matches!(self, Self::Gap | Self::Creation)
    }

    pub(super) fn series(self) -> Entry {
        let world = Options::default().universe(None).unwrap();
        match self {
            Self::Gap | Self::Creation => world.entry(Service::AnimeTracker, 1),
            Self::Repeating => world.entry(Service::TvTracker, 2),
            _ => world.entry(Service::TvTracker, 1),
        }
        .unwrap()
    }
}

pub(super) async fn connect(
    pool: &PgPool,
    root: &Path,
    sessions: &ProcessSessionRegistry<AdapterProcess>,
    id: &str,
    endpoint: String,
    credential: &str,
) -> Uuid {
    let directory = root.join(id);
    std::fs::create_dir(&directory).unwrap();
    let listener = UnixListener::bind(directory.join("endpoint")).unwrap();
    let address = endpoint.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            stream.write_all(address.as_bytes()).await.unwrap();
        }
    });
    let fixtures = std::env::var_os("TRAKKIN_APP_TEST_TRANSFER_FIXTURES")
        .expect("provide the directory of native fixture binaries");
    let target = launch::seed_provider_from(
        pool,
        &directory,
        id,
        id,
        &std::fs::canonicalize(Path::new(&fixtures).join(id)).unwrap(),
    )
    .await;
    let connection = Uuid::new_v4();
    let repo = PostgresConnectionRepository::new(pool.clone(), ConnectionMasterKey::new([7; 32]));
    repo.store_connection(CreateConnection {
        user_id: OWNER_ID,
        connection_id: connection,
        provider_id: target.provider_id.clone(),
        display_name: id.into(),
        settings: if id == PLEX {
            vec![ConfigurationValue {
                key: "server_url".into(),
                value: ScalarValue::Text(endpoint),
            }]
        } else {
            vec![]
        },
        secrets: std::iter::once(credential)
            .chain((id == SIMKL).then_some("refresh_token"))
            .map(|key| AdapterSecret {
                key: key.into(),
                value: b"fixture".to_vec(),
            })
            .collect(),
        created_at: OffsetDateTime::now_utc(),
    })
    .await
    .unwrap();
    let jobs = ConnectionDiscoveryStore::new(pool.clone());
    let worker = DiscoveryWorker::new(
        jobs.clone(),
        ConnectionCoordinator::new(
            repo,
            AdapterProcessLauncher::new(ResolverFixture(target)),
            sessions.clone(),
        ),
    );
    jobs.enqueue(OWNER_ID, connection, Uuid::new_v4(), None)
        .await
        .unwrap();
    assert!(worker.cycle().await.unwrap());
    let failure: Option<String> =
        sqlx::query_scalar("SELECT error FROM connection_discoveries WHERE connection_id = $1")
            .bind(connection)
            .fetch_one(pool)
            .await
            .unwrap();
    assert!(failure.is_none(), "{id}: {failure:?}");
    sqlx::query_scalar(
        r#"UPDATE sources
SET included = TRUE
WHERE connection_id = $1 AND provider_key_value = $2
RETURNING id
"#,
    )
    .bind(connection)
    .bind(if id == PLEX { "library:1" } else { "anime:20" })
    .fetch_one(pool)
    .await
    .unwrap()
}

pub(super) async fn plex(server: &MockServer, case: Case) {
    let series = case.series();
    let mut show = json!({
        "ratingKey": "11", "librarySectionID": 1, "type": "show", "title": series.title,
        "year": series.year, "guid": "plex://show/one", "showOrdering": "tmdbAiring",
        "Guid": [{"id":"tmdb://290154"}]
    });
    if matches!(case, Case::PlexWatched | Case::SimklWatched) {
        show.as_object_mut().unwrap().remove("showOrdering");
        show["Guid"] = json!([{"id":"tvdb://88"}]);
    }
    let first = json!({
        "ratingKey": "21", "librarySectionID": 1, "type": "episode", "title": "First",
        "guid": "plex://episode/one", "parentRatingKey": "10", "grandparentRatingKey": "11",
        "parentIndex": 1, "index": if case.gap() { 2 } else { 1 }
    });
    let played = Arc::new(AtomicBool::new(case != Case::SimklWatched));
    if case == Case::SimklWatched {
        let played = played.clone();
        Mock::given(method("GET"))
            .and(path("/:/scrobble"))
            .and(query_param("key", "21"))
            .respond_with(move |_: &wiremock::Request| {
                played.store(true, Ordering::SeqCst);
                ResponseTemplate::new(200)
            })
            .expect(1)
            .mount(server)
            .await;
    }
    for (route, body) in [
        (
            "/",
            json!({"machineIdentifier":"example","friendlyName":"Example"}),
        ),
        (
            "/library/sections/all",
            json!({"Directory":[{"key":"1","title":"Shows","type":"show","agent":"tv.plex.agents.series"}]}),
        ),
        (
            "/library/sections/1/prefs",
            json!({"Setting":[{"id":"showOrdering","value":"aired"}]}),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"MediaContainer":body})))
            .mount(server)
            .await;
    }
    for (kind, items) in [("2", vec![show]), ("3", vec![]), ("4", vec![first])] {
        let detail = items.first().map(|item| {
            let key = item["ratingKey"].as_str().unwrap();
            format!("/library/metadata/{key}")
        });
        let played = played.clone();
        let metadata = move |request: &wiremock::Request| {
            let mut rows = items.clone();
            for row in &mut rows {
                if request.url.path() == "/library/sections/1/all" {
                    row.as_object_mut().unwrap().remove("librarySectionID");
                }
                if kind == "4" && case != Case::Unknown {
                    row["viewCount"] = json!(usize::from(played.load(Ordering::SeqCst)));
                }
            }
            ResponseTemplate::new(200).set_body_json(json!({
                "MediaContainer":{"librarySectionID":1,"totalSize":rows.len(),"Metadata":rows}
            }))
        };
        Mock::given(method("GET"))
            .and(path("/library/sections/1/all"))
            .and(query_param("type", kind))
            .respond_with(metadata.clone())
            .mount(server)
            .await;
        if let Some(route) = detail {
            Mock::given(method("GET"))
                .and(path(route))
                .respond_with(metadata)
                .mount(server)
                .await;
        }
    }
}

pub(super) async fn simkl(server: &MockServer, case: Case) {
    let played = Arc::new(AtomicBool::new(case == Case::SimklWatched));
    let title = json!({
        "type":"anime", "anime_type":"tv", "title":"Second release",
        "ids":{"simkl":18, "tvdb":"88"}
    });
    for (route, body) in [
        (
            "/users/settings",
            json!({"user":{"name":"Alex"},"account":{"id":20}}),
        ),
        ("/search/id", json!([{"type":"anime","ids":{"simkl":18}}])),
        ("/anime/18", title.clone()),
        (
            "/anime/episodes/18",
            json!([
                {"episode":1,"aired":true,"tvdb":{"season":0,"episode":1}},
                {"episode":2,"aired":true,"tvdb":{"season":1,"episode":1}}
            ]),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/sync/activities"))
        .respond_with({
            let played = played.clone();
            move |_: &wiremock::Request| {
                let date = if played.load(Ordering::SeqCst) {
                    "2026-06-02T00:00:00Z"
                } else {
                    "2026-06-01T00:00:00Z"
                };
                ResponseTemplate::new(200)
                    .set_body_json(json!({"all":date,"anime":{"watching":date}}))
            }
        })
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/sync/all-items/anime"))
        .respond_with({
            let played = played.clone();
            move |_: &wiremock::Request| {
                let rows = if played.load(Ordering::SeqCst) {
                    json!([{
                        "show":title,"anime_type":"tv","status":"watching","user_rating":null,
                        "watched_episodes_count":1,"seasons":[{"number":1,"episodes":[{"number":2}]}]
                    }])
                } else {
                    json!([])
                };
                ResponseTemplate::new(200).set_body_json(json!({"anime":rows}))
            }
        })
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/sync/history"))
        .and(body_json(
            json!({"anime":[{"ids":{"simkl":18},"episodes":[{"number":2}]}]}),
        ))
        .respond_with(move |_: &wiremock::Request| {
            played.store(true, Ordering::SeqCst);
            ResponseTemplate::new(201).set_body_json(json!({"not_found":{}}))
        })
        .expect(u64::from(case == Case::PlexWatched))
        .mount(server)
        .await;
}

pub(super) async fn anilist(server: &MockServer, progress: Arc<AtomicU32>, case: Case) {
    let series = case.series();
    Mock::given(method("POST"))
        .respond_with(move |request: &wiremock::Request| {
            let body = request.body_json::<serde_json::Value>().unwrap();
            let operation = body["operationName"].as_str().unwrap();
            if operation == "SaveState" {
                assert!(matches!(case, Case::Reviewed | Case::Automatic | Case::Alias));
                assert_eq!(body["variables"], json!({"id": 10, "progress": 1, "status": "CURRENT"}));
                assert_eq!(progress.swap(1, Ordering::SeqCst), 0);
            }
            let mut media = json!({
                "id": 16021, "type": "ANIME", "status": "FINISHED",
                "episodes": series.total, "seasonYear": series.year, "title": {"userPreferred": series.title}
            });
            let status = match case {
                Case::Gap => "PAUSED",
                Case::Repeating => "REPEATING",
                _ => "CURRENT",
            };
            let mut entry = json!({
                "id": 10, "userId": 20, "mediaId": 16021, "status": status,
                "progress": progress.load(Ordering::SeqCst), "repeat": 0
            });
            let data = match operation {
                "ViewerIdentity" => json!({"Viewer": {"id": 20, "name": "Owner"}}),
                "LibraryPage" => {
                    entry["media"] = media;
                    let entries = if case == Case::Creation { vec![] } else { vec![entry] };
                    json!({"MediaListCollection": {"hasNextChunk": false, "lists": [{"entries": entries}]}})
                }
                "ResolveMedia" => {
                    if case != Case::Creation {
                        media["mediaListEntry"] = entry;
                    }
                    json!({"Media": media})
                }
                "SaveState" => json!({"SaveMediaListEntry": entry}),
                _ => return ResponseTemplate::new(400),
            };
            ResponseTemplate::new(200).set_body_json(json!({"data": data}))
        })
        .mount(server)
        .await;
}

pub(super) async fn myanimelist(server: &MockServer, progress: Arc<AtomicU32>, case: Case) {
    let series = case.series();
    Mock::given(header("authorization", "Bearer fixture"))
    .respond_with(move |request: &wiremock::Request| {
        let node = json!({"id":16021, "title":series.title, "status":"finished_airing", "num_episodes":series.total});
        let entry = || {
            let count = progress.load(Ordering::SeqCst);
            if case == Case::Repeating {
                json!({"status":"completed","num_episodes_watched":count,"num_times_rewatched":0,"is_rewatching":count!=series.total})
            } else {
                json!({"status":"watching","num_episodes_watched":count})
            }
        };
        let data = match (request.method.as_str(), request.url.path()) {
            ("GET", "/v2/users/@me") => json!({"id":20,"name":"Owner"}),
            ("GET", "/v2/users/@me/animelist") => json!({
                "data":[{"node":node,"list_status":entry()}],"paging":{}
            }),
            ("GET", "/v2/anime/16021") => {
                let mut media = node;
                media["my_list_status"] = entry();
                media
            }
            ("PUT", "/v2/anime/16021/my_list_status") => {
                if case == Case::Repeating {
                    let params = url::form_urlencoded::parse(&request.body)
                        .into_owned()
                        .collect::<std::collections::BTreeMap<_, _>>();
                    assert_eq!(params["num_watched_episodes"], "1");
                    assert_eq!(params["status"], "completed");
                    assert_eq!(params["is_rewatching"], "true");
                    assert_eq!(progress.swap(1, Ordering::SeqCst), series.total);
                } else {
                    assert_eq!(request.body, b"num_watched_episodes=1");
                    assert_eq!(progress.swap(1, Ordering::SeqCst), 0);
                }
                entry()
            }
            _ => return ResponseTemplate::new(400),
        };
        ResponseTemplate::new(200).set_body_json(data)
    })
    .mount(server)
    .await;
}
