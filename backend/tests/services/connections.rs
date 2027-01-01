use std::sync::Arc;

use time::{Duration, OffsetDateTime};
use trakkin::{
    adapters::{
        contract::{AdapterSecretPatch, AdapterSetting},
        sessions::ProcessSessionRegistry,
    },
    error::ApplicationErrorCode,
    models::auth::OWNER_ID,
    services::{
        connections::{
            ChangeConnectionChecks, ConnectionChecks, ConnectionService, ConnectionStatus,
            CreateConnection, MarkAuthenticationCancelled, PublishConnectionSnapshot,
            ReconfigureConnection, SaveAuthenticationStep, SourceSelection,
        },
        providers::{PostgresProviderRegistry, ProbedProviderRegistry},
    },
    storage::{
        catalog::CatalogStore,
        connections::{
            ConnectionMasterKey, ConnectionPersistenceError, PostgresConnectionRepository,
        },
        discovery::ConnectionDiscoveryStore,
    },
};
use trakkin_provider_sdk::{
    common::ScalarValue,
    control::model::{
        AccountSnapshot, AuthenticationProgress, AuthenticationPrompt, AuthenticationState,
        DiscoverSourcesResult, Key, OpenConnectionResult, SourceAvailability, SourceSnapshot, Term,
    },
};
use uuid::Uuid;

use crate::support::{catalog, connections, database::TestDatabase, providers};

const CONNECTION: Uuid = catalog::connection_id(catalog::SOURCE);

fn repository(database: &TestDatabase) -> PostgresConnectionRepository {
    PostgresConnectionRepository::new(database.pool.clone(), ConnectionMasterKey::new([7; 32]))
}

fn service(database: &TestDatabase) -> ConnectionService {
    let (pool, directory) = (database.pool.clone(), database.path());
    let providers = PostgresProviderRegistry::new(pool, directory, directory);
    ConnectionService::new(
        repository(database),
        ProcessSessionRegistry::default(),
        Arc::new(ProbedProviderRegistry::new(providers)),
    )
}

#[tokio::test]
async fn an_invalid_configuration_keeps_the_connection_ready() {
    let database = catalog::seeded_database().await;
    let repository = repository(&database);
    let service = service(&database);
    let setting = |key: &str| AdapterSetting {
        key: key.into(),
        value: ScalarValue::Text("another account".into()),
    };
    let secret = |key: &str| AdapterSecretPatch::Remove { key: key.into() };
    let reconfigure = |settings, secret_patches| {
        let command = ReconfigureConnection {
            connection_id: CONNECTION,
            settings,
            secret_patches,
            reconfigured_at: OffsetDateTime::now_utc(),
        };
        service.reconfigure_connection(OWNER_ID, command)
    };
    for keys in [&[""][..], &["duplicate", "duplicate"]] {
        let settings = keys.iter().copied().map(setting).collect();
        let secrets = keys.iter().copied().map(secret).collect();
        for (settings, secrets) in [(settings, Vec::new()), (Vec::new(), secrets)] {
            let error = reconfigure(settings, secrets).await.unwrap_err();
            assert_eq!(error.code, ApplicationErrorCode::InvalidRequest);
            let current = repository.get_connection_summary(CONNECTION).await;
            assert_eq!(current.unwrap().unwrap().status, ConnectionStatus::Ready);
        }
    }
    let changed = reconfigure(vec![setting("account")], Vec::new()).await;
    assert_eq!(changed.unwrap().status, ConnectionStatus::Pending);
    let stored = repository.load_connection(CONNECTION).await.unwrap();
    assert_eq!(stored.unwrap().settings, [setting("account")]);
}

#[tokio::test]
async fn a_rejected_timer_keeps_the_previous_checks() {
    let database = catalog::seeded_database().await;
    let service = service(&database);
    let checks = |timer: &str| ConnectionChecks {
        follow: false,
        timer: Some(timer.into()),
    };
    let change = |user, timer| {
        let command = ChangeConnectionChecks {
            connection_id: CONNECTION,
            checks: checks(timer),
            changed_at: OffsetDateTime::now_utc(),
        };
        service.change_checks(user, command)
    };
    let nightly = "0 3 * * *";
    let changed = change(OWNER_ID, nightly).await.unwrap();
    assert_eq!(changed.checks, checks(nightly));
    let error = change(OWNER_ID, "0 0 30 2 *").await.unwrap_err();
    assert_eq!(error.code, ApplicationErrorCode::InvalidField);
    assert_eq!(error.field_problems[0].path, "timer");
    assert!(change(Uuid::new_v4(), "0 4 * * *").await.is_err());
    let repository = repository(&database);
    let stored = repository.get_connection_summary(CONNECTION);
    assert_eq!(stored.await.unwrap().unwrap().checks, checks(nightly));
}

#[tokio::test]
async fn a_provider_sign_in_is_tracked_without_storing_its_prompt() {
    let database = catalog::seeded_database().await;
    let repository = repository(&database);
    let artifact = sqlx::query_scalar::<_, Uuid>("SELECT artifact_id FROM providers")
        .fetch_one(&database.pool)
        .await
        .unwrap();
    let now = OffsetDateTime::now_utc();
    let save = |id, state| {
        repository.save_authentication_step(SaveAuthenticationStep {
            expected_artifact: Some(artifact),
            authentication_id: id,
            connection_id: CONNECTION,
            method: "fixture/device".into(),
            step: AuthenticationProgress {
                authentication_id: "provider-authentication".into(),
                state,
            },
            expires_at: now + Duration::minutes(5),
            updated_at: now,
        })
    };
    let load = async |id| {
        let session = repository.load_authentication_session(id).await;
        session.unwrap().unwrap()
    };
    let first = Uuid::new_v4();
    let prompt = AuthenticationState::InputRequired {
        prompt: AuthenticationPrompt {
            user_code: "TRANSIENT-CODE".into(),
            ..Default::default()
        },
        retry_after: None,
    };
    save(first, prompt).await.unwrap();
    assert!(load(first).await.active);
    let stored = sqlx::query_scalar::<_, serde_json::Value>(
        "SELECT to_jsonb(authentication_sessions) FROM authentication_sessions",
    )
    .fetch_one(&database.pool)
    .await
    .unwrap();
    assert_eq!(stored["status"], "input_required");
    assert!(!stored.to_string().contains("TRANSIENT-CODE"));

    let completed = AuthenticationState::Completed {
        accounts: vec![AccountSnapshot {
            key: Key::new("fixture", "account"),
            display_name: "Account".into(),
        }],
    };
    save(first, completed).await.unwrap();
    let waiting = AuthenticationState::Waiting {
        prompt: None,
        retry_after: None,
    };
    let second = Uuid::new_v4();
    save(second, waiting).await.unwrap();
    let session = load(second).await;
    assert_eq!(
        session.provider_authentication_id,
        "provider-authentication"
    );
    assert!(!load(first).await.active);
    let connection = repository.load_connection(CONNECTION).await.unwrap();
    assert_eq!(connection.unwrap().secret_revision, 0);
}

#[tokio::test]
async fn a_provider_update_ends_the_sign_ins_that_the_old_release_started() {
    let database = catalog::seeded_database().await;
    let pool = &database.pool;
    let repository = repository(&database);
    let artifact = sqlx::query_scalar::<_, Uuid>("SELECT artifact_id FROM providers")
        .fetch_one(pool)
        .await
        .unwrap();
    let (authentication, now) = (Uuid::new_v4(), OffsetDateTime::now_utc());
    let save = |state| {
        repository.save_authentication_step(SaveAuthenticationStep {
            expected_artifact: Some(artifact),
            authentication_id: authentication,
            connection_id: CONNECTION,
            method: "fixture/device".into(),
            step: AuthenticationProgress {
                authentication_id: "provider-authentication".into(),
                state,
            },
            expires_at: now + Duration::minutes(5),
            updated_at: now,
        })
    };
    let waiting = AuthenticationState::Waiting {
        prompt: None,
        retry_after: None,
    };
    save(waiting).await.unwrap();
    let next = providers::seed_release(pool, artifact, "2.0.0", b"").await;
    sqlx::query("UPDATE providers SET artifact_id = $1")
        .bind(next)
        .execute(pool)
        .await
        .unwrap();
    let completed = AuthenticationState::Completed {
        accounts: Vec::new(),
    };
    let cancelled = MarkAuthenticationCancelled {
        authentication_id: authentication,
        connection_id: CONNECTION,
        expected_artifact: artifact,
        cancelled_at: now,
    };
    for outdated in [
        save(completed).await,
        repository.mark_authentication_cancelled(cancelled).await,
    ] {
        assert!(matches!(
            outdated,
            Err(ConnectionPersistenceError::ProviderReleaseChanged)
        ));
    }
    let session = repository.load_authentication_session(authentication).await;
    assert!(session.unwrap().unwrap().active);
}

fn library(key: &str, name: &str) -> SourceSnapshot {
    SourceSnapshot {
        key: Key::new("fixture", key),
        account_key: Key::new("fixture", "account"),
        display_name: name.into(),
        icon: None,
        kind: Term {
            namespace: "fixture".into(),
            name: "library".into(),
        },
        availability: SourceAvailability::Available,
    }
}

fn snapshot(libraries: &[SourceSnapshot]) -> PublishConnectionSnapshot {
    PublishConnectionSnapshot {
        connection_id: CONNECTION,
        expected_artifact: None,
        discovery_id: None,
        opened: OpenConnectionResult {
            accounts: vec![AccountSnapshot {
                key: libraries[0].account_key.clone(),
                display_name: "Alex".into(),
            }],
            icon: None,
        },
        discovered: DiscoverSourcesResult {
            sources: libraries.into(),
        },
        published_at: OffsetDateTime::now_utc(),
    }
}

#[tokio::test]
async fn discovery_keeps_the_choice_of_libraries_and_leaves_new_ones_out() {
    let database = TestDatabase::create().await;
    let repository = repository(&database);
    let create = CreateConnection {
        user_id: OWNER_ID,
        connection_id: CONNECTION,
        provider_id: "fixture".into(),
        display_name: "Home Library".into(),
        settings: Vec::new(),
        secrets: Vec::new(),
        created_at: OffsetDateTime::now_utc(),
    };
    repository.store_connection(create).await.unwrap();
    let created = repository.get_connection_summary(CONNECTION).await;
    let checks = created.unwrap().unwrap().checks;
    assert!(checks.follow);
    assert!(checks.timer.is_some());

    let publish = |snapshot| repository.publish_connection_snapshot(snapshot);
    let select = async |libraries: &[Uuid], scan| {
        let selection = SourceSelection {
            source_ids: libraries.into(),
            scan,
            ..Default::default()
        };
        let saved = repository.select_connection_sources(CONNECTION, selection);
        saved.await.unwrap();
    };
    let libraries = async || {
        let libraries = repository.list_connection_sources(CONNECTION).await;
        let mut libraries = libraries.unwrap();
        libraries.sort_by(|a, b| a.display_name.cmp(&b.display_name));
        libraries
    };
    let included = async || {
        let libraries = libraries().await.into_iter();
        let included = libraries.filter(|library| library.included);
        included
            .map(|library| library.source_id)
            .collect::<Vec<_>>()
    };
    let scope = async || {
        sqlx::query_as::<_, (i64, Uuid)>(
            "SELECT execution_revision, callback_key FROM connections WHERE id = $1",
        )
        .bind(CONNECTION)
        .fetch_one(&database.pool)
        .await
        .unwrap()
    };

    let mut anime = library("anime", "Anime");
    let first = snapshot(&[anime.clone()]);
    publish(first.clone()).await.unwrap();
    let found = libraries().await;
    assert_eq!(found.len(), 1);
    assert!(!found[0].included && !found[0].icon);
    let anime_id = found[0].source_id;
    select(&[anime_id], false).await;
    let initial_scope = scope().await;
    publish(first).await.unwrap();
    assert_eq!(scope().await, initial_scope);

    anime.display_name = "Anime renamed".into();
    anime.icon = Some("composite".into());
    let both = [anime, library("movies", "Movies")];
    let mut second = snapshot(&both);
    second.opened.icon = Some("avatar".into());
    publish(second.clone()).await.unwrap();
    assert_ne!(scope().await.1, initial_scope.1);
    let connection = repository.directory(OWNER_ID).await.unwrap().remove(0);
    assert!(connection.icon && !connection.provider_icon);
    let found = libraries().await;
    let [renamed, movies] = found.as_slice() else {
        panic!("expected two libraries")
    };
    assert_eq!(renamed.source_id, anime_id);
    assert_eq!(renamed.display_name, "Anime renamed");
    assert!(renamed.included && renamed.icon);
    assert!(!movies.included && !movies.icon);
    let movies_id = movies.source_id;
    select(&[], false).await;
    publish(second.clone()).await.unwrap();
    assert!(included().await.is_empty());
    select(&[movies_id], true).await;
    let scans = CatalogStore::new(database.pool.clone());
    assert_eq!(scans.claim().await.unwrap().unwrap().source_id, movies_id);
    assert!(scans.claim().await.unwrap().is_none());

    // A library that is away for a while stays chosen.
    publish(snapshot(&both[..1])).await.unwrap();
    select(&[anime_id], false).await;
    publish(second).await.unwrap();
    assert!(included().await.contains(&movies_id));

    // Another account has its own libraries, even if they have the same keys.
    let rebound = both.map(|library| SourceSnapshot {
        account_key: Key::new("fixture", "new-account"),
        ..library
    });
    publish(snapshot(&rebound)).await.unwrap();
    let found = libraries().await;
    assert_eq!(found.len(), 2);
    for library in found {
        assert!(!library.included);
        assert!(![anime_id, movies_id].contains(&library.source_id));
    }
    let removed = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM sources WHERE availability = 'removed' ORDER BY display_name",
    )
    .fetch_all(&database.pool)
    .await
    .unwrap();
    assert_eq!(removed, [anime_id, movies_id]);
}

#[tokio::test]
async fn only_the_running_discovery_can_publish_what_it_found() {
    let database = TestDatabase::create().await;
    connections::seed(&database.pool, OWNER_ID, CONNECTION, "fixture", "ready").await;
    let repository = repository(&database);
    let discoveries = ConnectionDiscoveryStore::new(database.pool.clone());
    let publish = |discovery| {
        let mut snapshot = snapshot(&[library("anime", "Anime")]);
        snapshot.discovery_id = discovery;
        repository.publish_connection_snapshot(snapshot)
    };
    let (cancelled, successor) = (Uuid::new_v4(), Uuid::new_v4());
    for discovery in [cancelled, successor] {
        let queued = discoveries.enqueue(OWNER_ID, CONNECTION, discovery, None);
        queued.await.unwrap();
        let claimed = discoveries.claim().await.unwrap().unwrap();
        assert_eq!(claimed.id, discovery);
        if discovery == cancelled {
            let cancel = discoveries.cancel(OWNER_ID, CONNECTION, cancelled);
            cancel.await.unwrap();
        }
        let lost = publish(Some(cancelled)).await;
        assert!(matches!(
            lost,
            Err(ConnectionPersistenceError::DiscoveryOwnershipLost)
        ));
        if discovery == cancelled {
            discoveries.finish(cancelled, None).await.unwrap();
        }
    }
    publish(Some(successor)).await.unwrap();
}
