#[allow(dead_code)]
#[path = "../support/launch.rs"]
mod launch;
#[path = "../support/mappings.rs"]
mod mappings;
#[path = "../support/sync.rs"]
mod sync;

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use mappings::{add_git_source, mapping_query, mapping_source};
use serde_json::json;
use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::{io::AsyncWriteExt, net::UnixListener};
use trakkin::{
    adapters::{
        contract::AdapterSecret,
        provider::{
            AdapterProcessLauncher,
            library::{Callback, ProcessGateway},
        },
        sessions::ProcessSessionRegistry,
    },
    models::{
        auth::OWNER_ID,
        catalog::{Field, ItemValue},
        mappings::{QueryMappings, SaveMapping},
        providers::{ProviderFuture, ProviderLaunchResolver, ProviderLaunchTarget},
        schedule::Schedule,
        sync::ReviewDecision,
    },
    services::{
        catalog::CatalogService,
        connections::{ConnectionCoordinator, CreateConnection, discovery::DiscoveryWorker},
        sync::{
            FindingKind, PolicyDraft, PreviewRequest, ProgressCounting, Resolver, Rules, Selected,
            Selection,
        },
    },
    storage::{
        catalog::{Browse, CatalogStore},
        connections::{ConnectionMasterKey, PostgresConnectionRepository},
        database::DatabaseRuntime,
        discovery::ConnectionDiscoveryStore,
        mappings::MappingUpdates,
        sync::{RunStatus, WriteStatus},
    },
};
use trakkin_fixtures::{Entry, Options, Service, git::GitServer};
use trakkin_provider_sdk::control::model::{ConfigurationValue, ScalarValue};
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

const PLEX: &str = "dev.trakkin.plex";

#[derive(Clone, Copy, Debug)]
enum ListProvider {
    AniList,
    MyAnimeList,
}

#[derive(Clone)]
struct ResolverFixture(ProviderLaunchTarget);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Case {
    Reviewed,
    Automatic,
    Unknown,
    Gap,
    Creation,
    Alias,
    Renumbered,
    Denied,
    Repeating,
}

impl ListProvider {
    fn is_mutation(self, request: &wiremock::Request) -> bool {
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

#[tokio::test]
#[ignore = "requires the cross-repository provider fixtures"]
async fn native_transfers() {
    webhook().await;
    for case in [
        Case::Reviewed,
        Case::Automatic,
        Case::Unknown,
        Case::Gap,
        Case::Creation,
        Case::Alias,
        Case::Renumbered,
        Case::Denied,
    ] {
        transfer(case, ListProvider::AniList).await;
    }
}

#[tokio::test]
#[ignore = "requires the cross-repository Plex and MyAnimeList fixtures"]
async fn myanimelist_transfer() {
    transfer(Case::Reviewed, ListProvider::MyAnimeList).await;
}

async fn connect(
    pool: &PgPool,
    root: &Path,
    sessions: &ProcessSessionRegistry<trakkin::adapters::provider::AdapterProcess>,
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

impl Case {
    fn gap(self) -> bool {
        matches!(self, Self::Gap | Self::Creation)
    }

    fn series(self) -> Entry {
        let world = Options::default().universe(None).unwrap();
        match self {
            Self::Gap | Self::Creation => world.entry(Service::AnimeTracker, 1),
            Self::Repeating => world.entry(Service::TvTracker, 2),
            _ => world.entry(Service::TvTracker, 1),
        }
        .unwrap()
    }
}

async fn plex(server: &MockServer, case: Case) {
    let series = case.series();
    let show = json!({
        "ratingKey": "11", "librarySectionID": 1, "type": "show", "title": series.title,
        "year": series.year, "guid": "plex://show/one", "showOrdering": "tmdbAiring",
        "Guid": [{"id":"tmdb://290154"}]
    });
    let mut first = json!({"ratingKey":"21","librarySectionID":1,"type":"episode","title":"First","guid":"plex://episode/one","parentRatingKey":"10","grandparentRatingKey":"11","parentIndex":1,"index":if case.gap(){2}else{1},"viewCount":1});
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

async fn anilist(server: &MockServer, progress: Arc<AtomicU32>, case: Case) {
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
            let status = match case { Case::Gap => "PAUSED", Case::Repeating => "REPEATING", _ => "CURRENT" };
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

async fn myanimelist(server: &MockServer, progress: Arc<AtomicU32>, case: Case) {
    let series = case.series();
    Mock::given(wiremock::matchers::header(
        "authorization",
        "Bearer fixture",
    ))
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
                    let params = url::form_urlencoded::parse(&request.body).into_owned().collect::<std::collections::BTreeMap<_,_>>();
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

async fn webhook() {
    eprintln!("Plex callback");
    let dir = tempfile::tempdir().unwrap();
    let db = DatabaseRuntime::start(dir.path()).await.unwrap();
    let pool = db.pool();
    let sessions = ProcessSessionRegistry::for_scope(pool.clone());
    let server = MockServer::start().await;
    plex(&server, Case::Reviewed).await;
    for (route, body) in [
        ("/api/v2/user", json!({"id":7,"username":"Member"})),
        (
            "/identity",
            json!({"MediaContainer":{"machineIdentifier":"example"}}),
        ),
        (
            "/api/v2/resources",
            json!([{"name":"Example","provides":"server","clientIdentifier":"example","accessToken":"fixture","owned":false,"connections":[]}]),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    let source = connect(
        &pool,
        dir.path(),
        &sessions,
        PLEX,
        server.uri(),
        "account_token",
    )
    .await;
    let catalog = CatalogService {
        store: CatalogStore::new(pool.clone()),
        gateway: Arc::new(ProcessGateway::new(sessions.clone())),
    };
    let target = catalog.store.target(source).await.unwrap();
    let key = catalog
        .store
        .callback_key(OWNER_ID, target.connection)
        .await
        .unwrap()
        .unwrap();
    let payload = |account| json!({"Account":{"id":account},"Server":{"uuid":"example"},"event":"library.new","Metadata":{"librarySectionID":1,"ratingKey":"21"}});
    let callback = |account| {
        Callback{media_type:b"multipart/form-data; boundary=example".to_vec(), body:format!("--example\r\nContent-Disposition: form-data; name=\"payload\"\r\n\r\n{}\r\n--example--\r\n",payload(account)).into_bytes()}
    };
    assert_eq!(catalog.callback(key, callback(8)).await.unwrap(), 403);
    assert!(
        catalog
            .store
            .items(OWNER_ID, &[source])
            .await
            .unwrap()
            .is_empty()
    );
    for _ in 0..2 {
        assert_eq!(catalog.callback(key, callback(7)).await.unwrap(), 204);
    }
    let items = catalog.store.items(OWNER_ID, &[source]).await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].1.key, "21");
    assert!(catalog.scan_next().await.unwrap());
    assert!(!catalog.scan_next().await.unwrap());
    assert!(
        catalog
            .store
            .items(OWNER_ID, &[source])
            .await
            .unwrap()
            .len()
            > 1
    );
    sqlx::query("UPDATE sources SET included = FALSE WHERE id = $1")
        .bind(source)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(catalog.callback(key, callback(7)).await.unwrap(), 404);
    assert!(
        catalog.gateway.describe(&target).await.is_err(),
        "excluded library still admitted"
    );
    sqlx::query("UPDATE sources SET included = TRUE WHERE id = $1")
        .bind(source)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE connections SET execution_revision = execution_revision + 1 WHERE id = $1")
        .bind(target.connection)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(catalog.callback(key, callback(7)).await.unwrap(), 404);
    assert!(
        catalog.gateway.describe(&target).await.is_err(),
        "old connection still admitted"
    );
    sessions.retire_all().await.unwrap();
    db.shutdown().await.unwrap();
}

async fn assert_catalog_type(
    store: &CatalogStore,
    source: Uuid,
    media_type: &str,
    expected_key: &str,
) {
    let fields = store.filters(OWNER_ID, source).await.unwrap();
    let field = fields
        .iter()
        .find(|field| field.selector.as_deref() == Some("text:type"))
        .expect("provider type is discoverable as text metadata");
    let page = store
        .browse(
            OWNER_ID,
            source,
            Browse {
                parent: None,
                descendants: true,
                search: None,
                filter: Some(format!(
                    "attribute=text:type&attribute={media_type}&attribute-op=exact"
                )),
                cursor: None,
                limit: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(field.label, "Type");
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].item.key, expected_key);
}

#[tokio::test]
#[ignore = "requires the cross-repository AniList and MyAnimeList fixtures"]
async fn reviewed_repeat_starts_once_across_independent_catalogs() {
    let dir = tempfile::tempdir().unwrap();
    let db = mappings::isolated_database(dir.path()).await;
    let pool = db.pool();
    let sessions = ProcessSessionRegistry::for_scope(pool.clone());
    let user_id = OWNER_ID;
    let input = MockServer::start().await;
    let output = MockServer::start().await;
    let episodes = Case::Repeating.series().total;
    let progress = Arc::new(AtomicU32::new(episodes));
    anilist(&input, Arc::new(AtomicU32::new(1)), Case::Repeating).await;
    myanimelist(&output, progress.clone(), Case::Repeating).await;
    let source = connect(
        &pool,
        dir.path(),
        &sessions,
        "dev.trakkin.anilist",
        input.uri(),
        "access_token",
    )
    .await;
    let destination = connect(
        &pool,
        dir.path(),
        &sessions,
        "dev.trakkin.myanimelist",
        output.uri(),
        "access_token",
    )
    .await;
    let gateway = Arc::new(ProcessGateway::new(sessions.clone()));
    let service = sync::open(&db, &dir.path().join("mappings"), gateway).await;
    let mappings = &service.preview.mappings;
    let fingerprint = mappings.state().await.unwrap().fingerprint;
    mappings.save(SaveMapping {
        expected_fingerprint: fingerprint,
        replaces: None,
        record: format!("co.anilist://media/16021 <=> net.myanimelist://anime/16021\n\nco.anilist://media/16021 :: episode(episode=1..{episodes}) <=> net.myanimelist://anime/16021 :: episode(episode=1..{episodes})"),
    }).await.unwrap();
    sync::scan(&service.catalog, [source, destination]).await;
    let request = PreviewRequest {
        sources: vec![source],
        destinations: vec![destination],
        memberships: Vec::new(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules {
            start_repeats: true,
            ..Default::default()
        },
        selections: vec![
            Selected {
                data: Selection::Progress,
                resolver: Resolver::Union,
            },
            Selected {
                data: Selection::Status,
                resolver: Resolver::Precedence,
            },
        ],
    };
    let policy = service
        .save_policy(
            user_id,
            None,
            PolicyDraft {
                name: "Repeat".into(),
                enabled: true,
                review: false,
                schedule: Schedule::Manual,
                request: request.clone(),
            },
        )
        .await
        .unwrap();
    let run = service
        .start(user_id, policy.id, false)
        .await
        .unwrap()
        .run
        .id;
    assert!(service.plan_next().await.unwrap());
    let planned = service.store.run(user_id, run).await.unwrap();
    assert_eq!(planned.run.status, RunStatus::AwaitingReview);
    assert_eq!(planned.writes.len(), 1);
    assert_eq!(planned.writes[0].document.fields.len(), 2);
    assert!(!service.execute_next().await.unwrap());
    assert_eq!(progress.load(Ordering::SeqCst), episodes);
    service
        .store
        .review(
            user_id,
            run,
            planned.run.review_token,
            None,
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    assert!(service.execute_next().await.unwrap());
    assert_eq!(
        service.store.run(user_id, run).await.unwrap().writes[0].status,
        WriteStatus::Applied
    );
    assert_eq!(progress.load(Ordering::SeqCst), 1);
    assert!(
        service
            .preview_request(user_id, &request)
            .await
            .unwrap()
            .writes
            .is_empty()
    );
    sessions.retire_all().await.unwrap();
    db.shutdown().await.unwrap();
}

async fn transfer(case: Case, provider: ListProvider) {
    eprintln!("Transfer to {provider:?}: {case:?}");
    let dir = tempfile::tempdir().unwrap();
    let db = mappings::isolated_database(dir.path()).await;
    let pool = db.pool();
    let sessions = ProcessSessionRegistry::for_scope(pool.clone());
    let plex_server = MockServer::start().await;
    plex(&plex_server, case).await;
    let list_server = MockServer::start().await;
    let progress = Arc::new(AtomicU32::new(if case == Case::Gap { 8 } else { 0 }));
    let (adapter, namespace, resource) = match provider {
        ListProvider::AniList => {
            anilist(&list_server, progress.clone(), case).await;
            ("dev.trakkin.anilist", "co.anilist", "media")
        }
        ListProvider::MyAnimeList => {
            myanimelist(&list_server, progress.clone(), case).await;
            ("dev.trakkin.myanimelist", "net.myanimelist", "anime")
        }
    };
    let source = connect(
        &pool,
        dir.path(),
        &sessions,
        PLEX,
        plex_server.uri(),
        "token",
    )
    .await;
    let destination = connect(
        &pool,
        dir.path(),
        &sessions,
        adapter,
        list_server.uri(),
        "access_token",
    )
    .await;
    let user_id = OWNER_ID;
    let gateway = Arc::new(ProcessGateway::new(sessions.clone()));
    let service = sync::open(&db, &dir.path().join("mappings"), gateway).await;
    let mappings = &service.preview.mappings;
    let remote = tempfile::tempdir().unwrap();
    let git = GitServer::open(remote.path()).await;
    let episodes = case.series().total;
    let bridge = format!(
        "{namespace}://{resource}/16021 :: episode(episode=1..{episodes}) <=> \
         org.themoviedb://tv/290154 :: episode(episode=1..{episodes}, season=1)"
    );
    let alias = matches!(case, Case::Alias | Case::Renumbered | Case::Denied);
    let bridge = if alias {
        let operator = if case == Case::Denied { "!<=>" } else { "<=>" };
        let episode = if case == Case::Renumbered { 2 } else { 1 };
        format!(
            "{bridge}\n\n# Reviewed Plex recording identity\n\"dev.trakkin.plex://server/example/item/21\" {operator} org.themoviedb://tv/290154 :: episode(episode={episode}, season=1)"
        )
    } else {
        bridge
    };
    let revision = git.commit(&bridge).await;
    let git_source = add_git_source(mappings, &git.remote).await;
    MappingUpdates::new(mappings.clone())
        .poll_due(OffsetDateTime::now_utc() + time::Duration::SECOND)
        .await
        .unwrap();
    let state = mappings.state().await.unwrap();
    assert_eq!(state.records, if alias { 2 } else { 1 });
    assert_eq!(
        state.active,
        if alias && case != Case::Denied { 2 } else { 1 }
    );
    assert_eq!(
        mapping_source(mappings, &git_source).await.revision,
        Some(revision)
    );
    let context = mappings
        .resolve_content(&["org.themoviedb://tv/290154".into()])
        .await
        .unwrap();
    assert_eq!(
        context.meanings.len(),
        if alias && case != Case::Denied { 2 } else { 1 }
    );
    assert_eq!(context.denials.len(), usize::from(case == Case::Denied));
    let scan = || sync::scan(&service.catalog, [source, destination]);
    scan().await;
    if case == Case::Reviewed {
        assert_catalog_type(&service.catalog.store, source, "episode", "21").await;
        assert_catalog_type(&service.catalog.store, destination, "anime", "16021").await;
    }
    let query = |user_id| QueryMappings {
        user_id,
        catalog_only: true,
        limit: 1,
        ..mapping_query()
    };
    let isolated = Uuid::new_v4();
    sqlx::query("INSERT INTO app_users (id, name) VALUES ($1, 'Isolated')")
        .bind(isolated)
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        mappings
            .query(query(isolated))
            .await
            .unwrap()
            .items
            .is_empty()
    );
    let visible = mappings.query(query(user_id)).await.unwrap();
    let record = &visible.items[0];
    assert!(record.in_catalog);
    assert!(!record.catalog_items.is_empty());
    assert!(
        record.catalog_items.iter().all(|item| {
            [source, destination].contains(&item.source_id) && !item.title.is_empty()
        })
    );
    if case == Case::Reviewed {
        let matched = record
            .catalog_items
            .iter()
            .find(|item| item.source_id == destination)
            .unwrap();
        assert!(matched.direct);
        assert_eq!(matched.reference, format!("{namespace}://{resource}/16021"));
        assert_eq!(matched.item_key, "16021");
        let item = service
            .catalog
            .store
            .item(user_id, matched.source_id, &matched.item_key)
            .await
            .unwrap();
        let expected = match provider {
            ListProvider::AniList => "ANIME",
            ListProvider::MyAnimeList => "anime",
        };
        assert_eq!(
            item.metadata["type"].values,
            [ScalarValue::Text(expected.into())]
        );
    }
    let outside = mappings
        .query(QueryMappings {
            catalog_only: false,
            ..query(isolated)
        })
        .await
        .unwrap();
    assert!(!outside.items[0].in_catalog);
    assert!(outside.items[0].catalog_items.is_empty());
    let request = PreviewRequest {
        sources: vec![source],
        destinations: vec![destination],
        memberships: Vec::new(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules {
            create_entries: case == Case::Creation,
            derive_status: case.gap(),
            ..Default::default()
        },
        selections: vec![Selected {
            data: Selection::Progress,
            resolver: Resolver::Union,
        }],
    };
    let policy = service
        .save_policy(
            user_id,
            None,
            PolicyDraft {
                name: "First".into(),
                enabled: true,
                review: case != Case::Automatic,
                schedule: Schedule::Manual,
                request: request.clone(),
            },
        )
        .await
        .unwrap();
    let run = service
        .start(user_id, policy.id, case != Case::Automatic)
        .await
        .unwrap()
        .run
        .id;
    assert!(service.plan_next().await.unwrap());
    let planned = service.store.run(user_id, run).await.unwrap();
    if case.gap() || matches!(case, Case::Unknown | Case::Renumbered | Case::Denied) {
        assert!(planned.writes.is_empty());
        let preview = service.preview_request(user_id, &request).await.unwrap();
        assert!(preview.writes.is_empty());
        let has = |kind| {
            preview
                .findings
                .summaries()
                .any(|finding| finding.kind == kind)
        };
        if case == Case::Denied {
            assert!(
                has(FindingKind::MappingDiagnostic),
                "{:?}",
                preview.findings
            );
        } else {
            assert_eq!(
                has(FindingKind::ProgressGap),
                case != Case::Unknown,
                "{:?}",
                preview.findings
            );
        }
        assert!(!service.execute_next().await.unwrap());
        assert!(
            !list_server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .any(|r| provider.is_mutation(r))
        );
        sessions.retire_all().await.unwrap();
        db.shutdown().await.unwrap();
        return;
    }
    assert_eq!(
        planned.run.status,
        if case == Case::Automatic {
            RunStatus::AwaitingReview
        } else {
            RunStatus::Previewed
        }
    );
    assert_eq!(planned.writes.len(), 1);
    let write = &planned.writes[0].document;
    assert_eq!(write.item_key, "16021");
    assert_eq!(write.fields.len(), 1);
    assert_eq!(
        write.fields[0].field,
        Field::Progress {
            axis: "episode".into()
        }
    );
    assert_eq!(write.fields[0].value, Some(ItemValue::Count(1)));
    assert!(
        write
            .contributors
            .iter()
            .any(|c| c.source == source && c.item_key == "21")
    );
    assert_eq!(progress.load(Ordering::SeqCst), 0);
    assert_eq!(write.contributors.len(), 1);
    if case == Case::Automatic {
        assert!(write.affects(Selection::History));
    }
    assert!(!service.execute_next().await.unwrap());
    service
        .store
        .review(
            user_id,
            run,
            planned.run.review_token,
            None,
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    assert!(service.execute_next().await.unwrap());
    assert_eq!(
        service.store.run(user_id, run).await.unwrap().writes[0].status,
        WriteStatus::Applied
    );
    assert_eq!(progress.load(Ordering::SeqCst), 1);
    scan().await;
    assert!(
        service
            .preview
            .preview(user_id, &request)
            .await
            .unwrap()
            .writes
            .is_empty()
    );
    assert_eq!(
        list_server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| provider.is_mutation(r))
            .count(),
        1
    );
    let reverse = PreviewRequest {
        sources: vec![destination],
        destinations: vec![source],
        memberships: Vec::new(),
        ..request
    };
    let preview = service.preview_request(user_id, &reverse).await.unwrap();
    assert!(preview.writes.is_empty());
    assert!(
        preview
            .findings
            .summaries()
            .any(|finding| finding.kind == FindingKind::UnsupportedDirection)
    );
    assert!(
        plex_server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .all(|r| !r.url.path().contains("scrobble"))
    );
    sessions.retire_all().await.unwrap();
    db.shutdown().await.unwrap();
}
