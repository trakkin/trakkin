use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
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
    matchers::{header, method, path, query_param},
};

use super::{Case, ListProvider};
use crate::support::launch;

pub(super) const PLEX: &str = "dev.trakkin.plex";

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
        secrets: vec![AdapterSecret {
            key: credential.into(),
            value: b"fixture".to_vec(),
        }],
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
    let show = json!({
        "ratingKey": "11", "librarySectionID": 1, "type": "show", "title": series.title,
        "year": series.year, "guid": "plex://show/one", "showOrdering": "tmdbAiring",
        "Guid": [{"id":"tmdb://290154"}]
    });
    let mut first = json!({
        "ratingKey": "21", "librarySectionID": 1, "type": "episode", "title": "First",
        "guid": "plex://episode/one", "parentRatingKey": "10", "grandparentRatingKey": "11",
        "parentIndex": 1, "index": if case.gap() { 2 } else { 1 }, "viewCount": 1
    });
    if case == Case::Unknown {
        first.as_object_mut().unwrap().remove("viewCount");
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
        ("/library/metadata/11", json!({"Metadata":[show]})),
        ("/library/metadata/21", json!({"Metadata":[first]})),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"MediaContainer":body})))
            .mount(server)
            .await;
    }
    for (kind, items) in [("2", vec![show]), ("3", vec![]), ("4", vec![first])] {
        Mock::given(method("GET"))
            .and(path("/library/sections/1/all"))
            .and(query_param("type", kind))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({"MediaContainer":{"totalSize":items.len(),"Metadata":items}}),
            ))
            .mount(server)
            .await;
    }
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
