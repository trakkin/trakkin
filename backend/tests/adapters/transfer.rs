mod providers;
mod webhook;

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

use sqlx::PgPool;
use time::OffsetDateTime;
use trakkin::{
    adapters::{provider::library::ProcessGateway, sessions::ProcessSessionRegistry},
    models::{
        auth::OWNER_ID,
        catalog::{Field, ItemValue},
        mappings::{QueryMappings, SaveMapping},
        schedule::Schedule,
        sync::ReviewDecision,
    },
    services::sync::{
        FindingKind, PolicyDraft, PreviewRequest, ProgressCounting, Resolver, Rules, Selected,
        Selection, SyncService,
    },
    storage::{
        catalog::{Browse, CatalogStore},
        mappings::{MappingStore, MappingUpdates},
        sync::{RunDetail, RunStatus, WriteStatus},
    },
};
use trakkin_fixtures::git::GitServer;
use trakkin_provider_sdk::control::model::ScalarValue;
use uuid::Uuid;
use wiremock::MockServer;

use self::providers::{PLEX, SIMKL, anilist, connect, myanimelist, plex, simkl};
use crate::support::{
    catalog::filter_query,
    database::prepared_directory,
    mappings::{self, add_git_source, mapping_query, mapping_source},
    sync,
};

#[derive(Clone, Copy, Debug)]
enum ListProvider {
    AniList,
    MyAnimeList,
}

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
    PlexWatched,
    SimklWatched,
}

async fn plan(service: &SyncService, request: &PreviewRequest, review: bool) -> RunDetail {
    let policy = service
        .save_policy(
            OWNER_ID,
            None,
            PolicyDraft {
                name: "Transfer".into(),
                enabled: true,
                review,
                schedule: Schedule::Manual,
                request: request.clone(),
            },
        )
        .await
        .unwrap();
    let run = service
        .start(OWNER_ID, policy.id, review)
        .await
        .unwrap()
        .run;
    assert!(service.plan_next().await.unwrap());
    service.store.run(OWNER_ID, run.id).await.unwrap()
}

async fn approve(service: &SyncService, planned: &RunDetail) {
    assert!(!service.execute_next().await.unwrap());
    let run = &planned.run;
    service
        .store
        .review(
            OWNER_ID,
            run.id,
            run.review_token,
            None,
            ReviewDecision::Approve,
        )
        .await
        .unwrap();
    assert!(service.execute_next().await.unwrap());
    let applied = service.store.run(OWNER_ID, run.id).await.unwrap();
    assert_eq!(applied.writes[0].status, WriteStatus::Applied);
}

async fn load_mappings(mappings: &Arc<MappingStore>, reference: &str, case: Case) {
    let remote = tempfile::tempdir().unwrap();
    let git = GitServer::open(remote.path()).await;
    let episodes = case.series().total;
    let mut bridge = format!(
        "{reference} :: episode(episode=1..{episodes}) <=> \
         org.themoviedb://tv/290154 :: episode(episode=1..{episodes}, season=1)"
    );
    let alias = match case {
        Case::Alias => Some(("<=>", 1)),
        Case::Renumbered => Some(("<=>", 2)),
        Case::Denied => Some(("!<=>", 1)),
        _ => None,
    };
    if let Some((operator, episode)) = alias {
        bridge.push_str("\n\n");
        if case == Case::Denied {
            bridge.push_str("# This recording only contains the preview.\n");
        }
        bridge.push_str(&format!(
            "\"dev.trakkin.plex://server/example/item/21\" {operator} \
             org.themoviedb://tv/290154 :: episode(episode={episode}, season=1)"
        ));
    }
    let revision = git.commit(&bridge).await;
    let git_source = add_git_source(mappings, &git.remote).await;
    MappingUpdates::new(mappings.clone())
        .poll_due(OffsetDateTime::now_utc() + time::Duration::SECOND)
        .await
        .unwrap();
    let state = mappings.state().await.unwrap();
    assert_eq!(state.records, if alias.is_some() { 2 } else { 1 });
    let active = if matches!(case, Case::Alias | Case::Renumbered) {
        2
    } else {
        1
    };
    assert_eq!(state.active, active);
    assert_eq!(
        mapping_source(mappings, &git_source).await.revision,
        Some(revision)
    );
    let context = mappings
        .resolve_content(&["org.themoviedb://tv/290154".into()])
        .await
        .unwrap();
    assert_eq!(context.meanings.len(), active as usize);
    assert_eq!(context.denials.len(), usize::from(case == Case::Denied));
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
        .find(|field| field.name == "text:type")
        .expect("provider type is discoverable as text metadata");
    let page = store
        .browse(
            OWNER_ID,
            source,
            Browse {
                parent: None,
                descendants: true,
                search: None,
                filter: Some(filter_query("all", &[("text:type", "eq", &[media_type])])),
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

async fn assert_catalog(
    pool: &PgPool,
    service: &SyncService,
    provider: ListProvider,
    reference: &str,
    source: Uuid,
    destination: Uuid,
) {
    let mappings = &service.preview.mappings;
    assert_catalog_type(&service.catalog.store, source, "episode", "21").await;
    assert_catalog_type(&service.catalog.store, destination, "anime", "16021").await;
    let query = |user_id| QueryMappings {
        user_id,
        catalog_only: true,
        limit: 1,
        ..mapping_query()
    };
    let isolated = Uuid::new_v4();
    sqlx::query("INSERT INTO app_users (id, name) VALUES ($1, 'Isolated')")
        .bind(isolated)
        .execute(pool)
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
    let visible = mappings.query(query(OWNER_ID)).await.unwrap();
    let record = &visible.items[0];
    assert!(!record.catalog_items.is_empty());
    assert!(
        record.catalog_items.iter().all(|item| {
            [source, destination].contains(&item.source_id) && !item.title.is_empty()
        })
    );
    let matched = record
        .catalog_items
        .iter()
        .find(|item| item.source_id == destination)
        .unwrap();
    assert!(matched.direct);
    assert_eq!(matched.reference, reference);
    assert_eq!(matched.item_key, "16021");
    let item = service
        .catalog
        .store
        .item(OWNER_ID, matched.source_id, &matched.item_key)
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
    let outside = mappings
        .query(QueryMappings {
            catalog_only: false,
            ..query(isolated)
        })
        .await
        .unwrap();
    assert!(outside.items[0].catalog_items.is_empty());
}

async fn assert_blocked(service: &SyncService, request: &PreviewRequest, case: Case) {
    let preview = service.preview_request(OWNER_ID, request).await.unwrap();
    assert!(preview.writes.is_empty());
    let has = |kind| {
        preview
            .findings
            .summaries()
            .any(|finding| finding.kind == kind)
    };
    if matches!(case, Case::Denied | Case::Renumbered) {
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
}

fn assert_proposed_progress(planned: &RunDetail, source: Uuid, case: Case) {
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
    assert_eq!(write.contributors.len(), 1);
    let contributor = write.contributors.first().unwrap();
    assert_eq!(contributor.source, source);
    assert_eq!(contributor.item_key, "21");
    if case == Case::Automatic {
        assert!(write.affects(Selection::History));
    }
}

async fn transfer(case: Case, provider: ListProvider) {
    eprintln!("Transfer to {provider:?}: {case:?}");
    let dir = prepared_directory().await;
    let db = mappings::isolated_database(dir.path()).await;
    let pool = db.pool();
    let sessions = ProcessSessionRegistry::for_scope(pool.clone());
    let plex_server = MockServer::start().await;
    plex(&plex_server, case).await;
    let list_server = MockServer::start().await;
    let progress = Arc::new(AtomicU32::new(if case == Case::Gap { 8 } else { 0 }));
    let (adapter, reference) = match provider {
        ListProvider::AniList => {
            anilist(&list_server, progress.clone(), case).await;
            ("dev.trakkin.anilist", "co.anilist://media/16021")
        }
        ListProvider::MyAnimeList => {
            myanimelist(&list_server, progress.clone(), case).await;
            ("dev.trakkin.myanimelist", "net.myanimelist://anime/16021")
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
    let gateway = Arc::new(ProcessGateway::new(sessions.clone()));
    let service = sync::open(&db, &dir.path().join("mappings"), gateway).await;
    let mappings = &service.preview.mappings;
    load_mappings(mappings, reference, case).await;
    let scan = || sync::scan(&service.catalog, [source, destination]);
    scan().await;
    if case == Case::Reviewed {
        assert_catalog(&pool, &service, provider, reference, source, destination).await;
    }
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
    let planned = plan(&service, &request, case != Case::Automatic).await;
    let blocked = case.gap() || matches!(case, Case::Unknown | Case::Renumbered | Case::Denied);
    if blocked {
        assert!(planned.writes.is_empty());
        assert_blocked(&service, &request, case).await;
    } else {
        assert_proposed_progress(&planned, source, case);
        assert_eq!(progress.load(Ordering::SeqCst), 0);
        approve(&service, &planned).await;
        assert_eq!(progress.load(Ordering::SeqCst), 1);
        scan().await;
        assert!(
            service
                .preview_request(OWNER_ID, &request)
                .await
                .unwrap()
                .writes
                .is_empty()
        );
        let reverse = PreviewRequest {
            sources: vec![destination],
            destinations: vec![source],
            memberships: Vec::new(),
            ..request
        };
        let preview = service.preview_request(OWNER_ID, &reverse).await.unwrap();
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
    }
    assert_eq!(
        list_server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| provider.is_mutation(r))
            .count(),
        usize::from(!blocked)
    );
    sessions.retire_all().await.unwrap();
    db.shutdown().await.unwrap();
}

async fn transfer_episode(case: Case) {
    let dir = prepared_directory().await;
    let db = mappings::isolated_database(dir.path()).await;
    let pool = db.pool();
    let sessions = ProcessSessionRegistry::for_scope(pool.clone());
    let plex_server = MockServer::start().await;
    let simkl_server = MockServer::start().await;
    plex(&plex_server, case).await;
    simkl(&simkl_server, case).await;
    let plex = connect(
        &pool,
        dir.path(),
        &sessions,
        PLEX,
        plex_server.uri(),
        "token",
    )
    .await;
    let simkl = connect(
        &pool,
        dir.path(),
        &sessions,
        SIMKL,
        simkl_server.uri(),
        "access_token",
    )
    .await;
    let (source, destination, key) = if case == Case::PlexWatched {
        (plex, simkl, "18:1:2")
    } else {
        (simkl, plex, "21")
    };
    let gateway = Arc::new(ProcessGateway::new(sessions.clone()));
    let service = sync::open(&db, dir.path(), gateway).await;
    sync::scan(&service.catalog, [source, destination]).await;
    let request = PreviewRequest {
        sources: vec![source],
        destinations: vec![destination],
        memberships: Vec::new(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules {
            create_entries: case == Case::PlexWatched,
            ..Default::default()
        },
        selections: vec![Selected {
            data: Selection::Progress,
            resolver: Resolver::Union,
        }],
    };
    let planned = plan(&service, &request, true).await;
    assert_eq!(planned.writes.len(), 1, "{planned:?}");
    let write = &planned.writes[0].document;
    assert_eq!(write.item_key, key);
    assert_eq!(write.fields[0].field, Field::Completed);
    assert_eq!(write.fields[0].value, Some(ItemValue::Flag(true)));
    approve(&service, &planned).await;
    sync::scan(&service.catalog, [source, destination]).await;
    assert!(
        service
            .preview_request(OWNER_ID, &request)
            .await
            .unwrap()
            .writes
            .is_empty()
    );
    sessions.retire_all().await.unwrap();
    db.shutdown().await.unwrap();
}

#[tokio::test]
#[ignore = "requires the cross-repository provider fixtures"]
async fn plex_to_simkl_matches_an_episode_in_an_untracked_release() {
    transfer_episode(Case::PlexWatched).await;
}

#[tokio::test]
#[ignore = "requires the cross-repository provider fixtures"]
async fn simkl_to_plex_matches_an_episode_despite_different_numbering() {
    transfer_episode(Case::SimklWatched).await;
}

#[tokio::test]
#[ignore = "requires the cross-repository provider fixtures"]
async fn plex_to_anilist() {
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
async fn plex_to_myanimelist() {
    transfer(Case::Reviewed, ListProvider::MyAnimeList).await;
}

#[tokio::test]
#[ignore = "requires the cross-repository AniList and MyAnimeList fixtures"]
async fn reviewed_repeat_starts_once_across_independent_catalogs() {
    let dir = prepared_directory().await;
    let db = mappings::isolated_database(dir.path()).await;
    let pool = db.pool();
    let sessions = ProcessSessionRegistry::for_scope(pool.clone());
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
    let range = format!("episode(episode=1..{episodes})");
    mappings
        .save(SaveMapping {
            expected_fingerprint: fingerprint,
            replaces: None,
            record: format!(
                "co.anilist://media/16021 <=> net.myanimelist://anime/16021\n\n\
             co.anilist://media/16021 :: {range} <=> net.myanimelist://anime/16021 :: {range}"
            ),
        })
        .await
        .unwrap();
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
    let planned = plan(&service, &request, false).await;
    assert_eq!(planned.run.status, RunStatus::AwaitingReview);
    assert_eq!(planned.writes.len(), 1);
    assert_eq!(planned.writes[0].document.fields.len(), 2);
    assert_eq!(progress.load(Ordering::SeqCst), episodes);
    approve(&service, &planned).await;
    assert_eq!(progress.load(Ordering::SeqCst), 1);
    assert!(
        service
            .preview_request(OWNER_ID, &request)
            .await
            .unwrap()
            .writes
            .is_empty()
    );
    sessions.retire_all().await.unwrap();
    db.shutdown().await.unwrap();
}
