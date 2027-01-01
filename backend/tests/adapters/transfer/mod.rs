mod services;

use std::{
    env, fs,
    path::Path,
    sync::{Arc, atomic::Ordering},
};

use serde_json::json;
use time::OffsetDateTime;
use tokio::{io::AsyncWriteExt, net::UnixListener};
use trakkin::{
    adapters::{
        contract::AdapterSecret,
        provider::{
            AdapterProcess, AdapterProcessLauncher,
            library::{Callback, ProcessGateway},
        },
        sessions::ProcessSessionRegistry,
    },
    models::{
        auth::OWNER_ID,
        catalog::{Field, ItemValue},
        providers::{ProviderFuture, ProviderLaunchResolver, ProviderLaunchTarget},
        sync::{PreviewRequest, ProposedWrite, ReviewDecision},
    },
    services::{
        connections::{ConnectionCoordinator, CreateConnection, discovery::DiscoveryWorker},
        sync::{FindingKind, PolicyDraft, Resolver, Selection, SyncService},
    },
    storage::{
        connections::{ConnectionMasterKey, PostgresConnectionRepository},
        discovery::ConnectionDiscoveryStore,
        sync::WriteStatus,
    },
};
use uuid::Uuid;

use self::services::{EPISODES, Service, anilist, myanimelist, plex, simkl};
use crate::support::{
    builders::{request, selected},
    database::TestDatabase,
    mappings, providers, sync,
};

/// The app with programs of the official providers that talk to mocked services.
struct Transfer {
    database: TestDatabase,
    sessions: ProcessSessionRegistry<AdapterProcess>,
    service: SyncService,
}

#[derive(Clone)]
struct Installed(ProviderLaunchTarget);

impl ProviderLaunchResolver for Installed {
    fn resolve_provider(&self, id: &str) -> ProviderFuture<'_, ProviderLaunchTarget> {
        assert_eq!(self.0.provider_id, id);
        Box::pin(async { Ok(self.0.clone()) })
    }
}

impl Transfer {
    async fn open() -> Self {
        let database = TestDatabase::create().await;
        let sessions = ProcessSessionRegistry::for_scope(database.pool.clone());
        let gateway = Arc::new(ProcessGateway::new(sessions.clone()));
        Self {
            service: sync::open(&database.pool, database.path(), gateway).await,
            sessions,
            database,
        }
    }

    /// Connects to a service and returns its library.
    async fn connect(&self, service: &Service) -> Uuid {
        let (pool, id) = (&self.database.pool, service.provider);
        let directory = self.database.path().join(id);
        fs::create_dir(&directory).unwrap();
        let listener = UnixListener::bind(directory.join("endpoint")).unwrap();
        let endpoint = service.server.uri();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                stream.write_all(endpoint.as_bytes()).await.unwrap();
            }
        });
        let programs = env::var_os("TRAKKIN_APP_TEST_TRANSFER_FIXTURES")
            .expect("provide the directory of native fixture binaries");
        let program = fs::canonicalize(Path::new(&programs).join(id)).unwrap();
        let target = providers::seed_executable(pool, &directory, id, program).await;
        let connection = Uuid::new_v4();
        let connections =
            PostgresConnectionRepository::new(pool.clone(), ConnectionMasterKey::new([7; 32]));
        let secrets = service.secrets.iter().map(|key| AdapterSecret {
            key: (*key).into(),
            value: b"fixture".to_vec(),
        });
        let create = CreateConnection {
            user_id: OWNER_ID,
            connection_id: connection,
            provider_id: target.provider_id.clone(),
            display_name: id.into(),
            settings: service.settings.clone(),
            secrets: secrets.collect(),
            created_at: OffsetDateTime::now_utc(),
        };
        connections.store_connection(create).await.unwrap();
        let launcher = AdapterProcessLauncher::new(Installed(target));
        let discoveries = ConnectionDiscoveryStore::new(pool.clone());
        let worker = DiscoveryWorker::new(
            discoveries.clone(),
            ConnectionCoordinator::new(connections, launcher, self.sessions.clone()),
        );
        let job = discoveries.enqueue(OWNER_ID, connection, Uuid::new_v4(), None);
        job.await.unwrap();
        assert!(worker.cycle().await.unwrap());
        let job = discoveries.get_for_user(OWNER_ID, connection).await;
        assert_eq!(job.unwrap().unwrap().error, None, "{id}");
        sqlx::query_scalar(
            r#"
UPDATE sources SET included = TRUE
WHERE connection_id = $1 AND provider_key_value = $2
RETURNING id
"#,
        )
        .bind(connection)
        .bind(service.library)
        .fetch_one(pool)
        .await
        .unwrap()
    }

    /// Syncs the only difference between two libraries, which a second sync doesn't find again.
    async fn sync(&self, request: PreviewRequest) -> ProposedWrite {
        let (service, store) = (&self.service, &self.service.store);
        let libraries = [request.sources[0], request.destinations[0]];
        sync::scan(&service.catalog, libraries).await;
        let draft = PolicyDraft {
            name: "Transfer".into(),
            enabled: true,
            review: true,
            request: request.clone(),
        };
        let policy = service.save_policy(OWNER_ID, None, draft).await.unwrap();
        let run = service.start(OWNER_ID, policy.id, false).await.unwrap();
        let run = run.run.id;
        assert!(service.plan_next().await.unwrap());
        let planned = store.run(OWNER_ID, run).await.unwrap();
        let findings = store.findings(OWNER_ID, Some(run), None).await;
        assert_eq!(planned.writes.len(), 1, "{findings:?}");
        let (token, approve) = (planned.run.review_token, ReviewDecision::Approve);
        let approved = store.review(OWNER_ID, run, token, None, approve).await;
        approved.unwrap();
        assert!(service.execute_next().await.unwrap());
        let mut applied = store.run(OWNER_ID, run).await.unwrap();
        let write = &applied.writes[0];
        assert_eq!(write.status, WriteStatus::Applied, "{:?}", write.error);
        sync::scan(&service.catalog, libraries).await;
        let next = service.preview_request(OWNER_ID, &request).await.unwrap();
        assert!(next.writes.is_empty());
        applied.writes.remove(0).document
    }
}

#[tokio::test]
#[ignore = "requires the cross-repository provider fixtures"]
async fn an_episode_played_in_plex_becomes_progress_in_anilist_and_myanimelist() {
    for (tracker, reference) in [
        (anilist(0, false).await, "co.anilist://media/16021"),
        (myanimelist(0).await, "net.myanimelist://anime/16021"),
    ] {
        let transfer = Transfer::open().await;
        let media = plex("tmdb://290154", true).await;
        let source = transfer.connect(&media).await;
        let destination = transfer.connect(&tracker).await;
        let record = format!(
            "{reference} :: episode(episode=1..{EPISODES}) <=> \
             org.themoviedb://tv/290154 :: episode(episode=1..{EPISODES}, season=1)"
        );
        mappings::save(&transfer.service.preview.mappings, record).await;
        let write = transfer.sync(request([source], [destination])).await;
        assert_eq!(write.item_key, "16021");
        assert_eq!(write.fields.len(), 1);
        assert!(matches!(write.fields[0].field, Field::Progress { .. }));
        assert_eq!(write.fields[0].value, Some(ItemValue::Count(1)));
        assert_eq!(write.contributors.first().unwrap().item_key, "21");
        assert_eq!(tracker.progress.load(Ordering::SeqCst), 1);

        // Plex only knows single episodes, so a counter can't go back.
        let reverse = request([destination], [source]);
        let reverse = transfer.service.preview_request(OWNER_ID, &reverse).await;
        let reverse = reverse.unwrap();
        assert!(reverse.writes.is_empty());
        let mut findings = reverse.findings.summaries();
        assert!(findings.any(|finding| finding.kind == FindingKind::UnsupportedDirection));
        transfer.sessions.retire_all().await.unwrap();
    }
}

#[tokio::test]
#[ignore = "requires the cross-repository provider fixtures"]
async fn plex_and_simkl_match_an_episode_that_they_number_differently() {
    for played_in_plex in [true, false] {
        let transfer = Transfer::open().await;
        let plex = plex("tvdb://88", played_in_plex).await;
        let simkl = simkl(!played_in_plex).await;
        let mut libraries = [
            transfer.connect(&plex).await,
            transfer.connect(&simkl).await,
        ];
        if !played_in_plex {
            libraries.reverse();
        }
        let mut request = request([libraries[0]], [libraries[1]]);
        request.rules.create_entries = true;
        let write = transfer.sync(request).await;
        let key = if played_in_plex { "18:1:2" } else { "21" };
        assert_eq!(write.item_key, key);
        for service in [plex, simkl] {
            assert_eq!(service.progress.load(Ordering::SeqCst), 1);
        }
        transfer.sessions.retire_all().await.unwrap();
    }
}

#[tokio::test]
#[ignore = "requires the cross-repository provider fixtures"]
async fn a_repeat_started_in_anilist_starts_once_in_myanimelist() {
    let transfer = Transfer::open().await;
    let origin = anilist(1, true).await;
    let source = transfer.connect(&origin).await;
    let tracker = myanimelist(EPISODES).await;
    let destination = transfer.connect(&tracker).await;
    let episodes = format!("episode(episode=1..{EPISODES})");
    let record = format!(
        "co.anilist://media/16021 <=> net.myanimelist://anime/16021\n\n\
         co.anilist://media/16021 :: {episodes} <=> net.myanimelist://anime/16021 :: {episodes}"
    );
    mappings::save(&transfer.service.preview.mappings, record).await;
    let mut request = request([source], [destination]);
    request.rules.start_repeats = true;
    let status = selected(Selection::Status, Resolver::Precedence);
    request.selections.push(status);
    let write = transfer.sync(request).await;
    assert_eq!(write.fields.len(), 2);
    assert_eq!(tracker.progress.load(Ordering::SeqCst), 1);
    transfer.sessions.retire_all().await.unwrap();
}

#[tokio::test]
#[ignore = "requires the cross-repository provider fixtures"]
async fn a_plex_callback_only_updates_the_included_library_of_its_account() {
    let transfer = Transfer::open().await;
    let pool = &transfer.database.pool;
    let mut media = plex("tmdb://290154", true).await;
    media.secrets = &["account_token"];
    let source = transfer.connect(&media).await;
    let catalog = &transfer.service.catalog;
    let store = &catalog.store;
    let target = store.target(source).await.unwrap();
    let key = store.callback_key(OWNER_ID, target.connection).await;
    let key = key.unwrap().unwrap();
    let callback = async |account: u32| {
        let payload = json!({
            "Account": { "id": account },
            "Server": { "uuid": "example" },
            "event": "library.new",
            "Metadata": { "librarySectionID": 1, "ratingKey": "21" }
        });
        let body = format!(
            "--example\r\nContent-Disposition: form-data; name=\"payload\"\r\n\r\n\
             {payload}\r\n--example--\r\n"
        );
        let callback = Callback {
            media_type: b"multipart/form-data; boundary=example".to_vec(),
            body: body.into_bytes(),
        };
        catalog.callback(key, callback).await.unwrap()
    };
    let items = async || store.items(OWNER_ID, &[source]).await.unwrap();
    assert_eq!(callback(8).await, 403);
    assert!(items().await.is_empty());
    for _ in 0..2 {
        assert_eq!(callback(7).await, 204);
    }
    let changed = items().await;
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].1.key, "21");
    assert!(catalog.scan_next().await.unwrap());
    assert!(!catalog.scan_next().await.unwrap());
    assert!(items().await.len() > 1);

    for change in [
        "UPDATE sources SET included = FALSE",
        "UPDATE connections SET execution_revision = execution_revision + 1",
    ] {
        sqlx::query(change).execute(pool).await.unwrap();
        assert_eq!(callback(7).await, 404, "{change}");
        assert!(catalog.gateway.describe(&target).await.is_err(), "{change}");
        sqlx::query("UPDATE sources SET included = TRUE")
            .execute(pool)
            .await
            .unwrap();
    }
    transfer.sessions.retire_all().await.unwrap();
}
