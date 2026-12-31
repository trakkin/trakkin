use trakkin::{
    adapters::{provider::AdapterProcess, sessions::ProcessSessionRegistry},
    models::auth::OWNER_ID,
    services::connections::SourceSelection,
    storage::{
        connections::{ConnectionMasterKey, PostgresConnectionRepository},
        database::DatabaseRuntime,
        discovery::ConnectionDiscoveryStore,
    },
};
use trakkin_provider_sdk::common::ScalarValue;

use crate::support::{
    catalog,
    database::prepared_directory,
    http::{CONNECTION_ID, static_provider_registry, timestamp},
};

#[tokio::test]
async fn invalid_configuration_changes_preserve_ready_connections() {
    use trakkin::{
        adapters::contract::{AdapterSecretPatch, AdapterSetting},
        error::ApplicationErrorCode,
        services::connections::*,
    };
    let (_directory, database) = catalog::seeded_database().await;
    let repository =
        PostgresConnectionRepository::new(database.pool(), ConnectionMasterKey::new([7; 32]));
    let service = ConnectionService::new(
        repository.clone(),
        ProcessSessionRegistry::<AdapterProcess>::default(),
        static_provider_registry(),
    );
    for keys in [vec![""], vec!["duplicate", "duplicate"]] {
        for secret_patches in [false, true] {
            let command = ReconfigureConnection {
                connection_id: CONNECTION_ID,
                settings: if secret_patches {
                    Vec::new()
                } else {
                    keys.iter()
                        .map(|key| AdapterSetting {
                            key: (*key).to_owned(),
                            value: ScalarValue::Text("value".to_owned()),
                        })
                        .collect()
                },
                secret_patches: if secret_patches {
                    keys.iter()
                        .map(|key| AdapterSecretPatch::Remove {
                            key: (*key).to_owned(),
                        })
                        .collect()
                } else {
                    Vec::new()
                },
                reconfigured_at: timestamp(0),
            };
            let error = service
                .reconfigure_connection(OWNER_ID, command)
                .await
                .expect_err("invalid keys rejected");
            assert_eq!(error.code, ApplicationErrorCode::InvalidRequest);
            assert_eq!(
                repository
                    .get_connection_summary(CONNECTION_ID)
                    .await
                    .unwrap()
                    .unwrap()
                    .status,
                ConnectionStatus::Ready
            );
        }
    }
    let reconfigure = service.reconfigure_connection(
        OWNER_ID,
        ReconfigureConnection {
            connection_id: CONNECTION_ID,
            settings: vec![AdapterSetting {
                key: "account".into(),
                value: ScalarValue::Text("another account".into()),
            }],
            secret_patches: Vec::new(),
            reconfigured_at: timestamp(1),
        },
    );
    assert_eq!(reconfigure.await.unwrap().status, ConnectionStatus::Pending);
    assert_eq!(
        repository
            .load_connection(CONNECTION_ID)
            .await
            .unwrap()
            .unwrap()
            .settings,
        vec![AdapterSetting {
            key: "account".into(),
            value: ScalarValue::Text("another account".into())
        }]
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_rejected_timer_keeps_the_previous_checks() {
    use trakkin::{
        error::ApplicationErrorCode,
        services::connections::{ChangeConnectionChecks, ConnectionChecks, ConnectionService},
    };
    let (_directory, database) = catalog::seeded_database().await;
    let repository =
        PostgresConnectionRepository::new(database.pool(), ConnectionMasterKey::new([7; 32]));
    let service = ConnectionService::new(
        repository.clone(),
        ProcessSessionRegistry::<AdapterProcess>::default(),
        static_provider_registry(),
    );
    let change = |user, timer: &str| {
        service.change_checks(
            user,
            ChangeConnectionChecks {
                connection_id: CONNECTION_ID,
                checks: ConnectionChecks {
                    follow: false,
                    timer: Some(timer.into()),
                },
                changed_at: timestamp(1),
            },
        )
    };
    let nightly = ConnectionChecks {
        follow: false,
        timer: Some("0 3 * * *".into()),
    };
    let changed = change(OWNER_ID, "0 3 * * *").await.unwrap();
    assert_eq!(changed.checks, nightly);
    let error = change(OWNER_ID, "0 0 30 2 *").await.unwrap_err();
    assert_eq!(error.code, ApplicationErrorCode::InvalidField);
    assert_eq!(error.field_problems[0].path, "timer");
    assert!(change(uuid::Uuid::new_v4(), "0 4 * * *").await.is_err());
    let stored = repository.get_connection_summary(CONNECTION_ID).await;
    assert_eq!(stored.unwrap().unwrap().checks, nightly);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn authentication_tracks_lifecycle_without_persisting_its_prompt() {
    use trakkin::services::connections::SaveAuthenticationStep;
    use trakkin_provider_sdk::control::model::{
        AccountSnapshot, AuthenticationProgress, AuthenticationPrompt, AuthenticationState, Key,
    };

    let (_directory, database) = catalog::seeded_database().await;
    let repository =
        PostgresConnectionRepository::new(database.pool(), ConnectionMasterKey::new([7; 32]));
    let artifact = sqlx::query_scalar("SELECT artifact_id FROM providers")
        .fetch_one(&database.pool())
        .await
        .unwrap();
    let authentication_id = uuid::Uuid::new_v4();
    let mut command = SaveAuthenticationStep {
        expected_artifact: Some(artifact),
        authentication_id,
        connection_id: CONNECTION_ID,
        method: "fixture/device".into(),
        step: AuthenticationProgress {
            authentication_id: "provider-authentication".into(),
            state: AuthenticationState::InputRequired {
                prompt: AuthenticationPrompt {
                    user_code: "TRANSIENT-CODE".into(),
                    ..Default::default()
                },
                retry_after: None,
            },
        },
        expires_at: timestamp(300),
        updated_at: timestamp(1),
    };
    repository
        .save_authentication_step(command.clone())
        .await
        .unwrap();
    assert!(
        repository
            .load_authentication_session(authentication_id)
            .await
            .unwrap()
            .unwrap()
            .active
    );
    let stored: serde_json::Value = sqlx::query_scalar(
        r#"
SELECT to_jsonb(authentication_sessions)
FROM authentication_sessions
WHERE id = $1
"#,
    )
    .bind(authentication_id)
    .fetch_one(&database.pool())
    .await
    .unwrap();
    assert_eq!(stored["status"], "input_required");
    assert!(!stored.to_string().contains("TRANSIENT-CODE"));

    command.step.state = AuthenticationState::Completed {
        accounts: vec![AccountSnapshot {
            key: Key::new("fixture", "account"),
            display_name: "Account".into(),
        }],
    };
    command.updated_at = timestamp(2);
    repository
        .save_authentication_step(command.clone())
        .await
        .unwrap();
    let successor = uuid::Uuid::new_v4();
    command.authentication_id = successor;
    command.step.state = AuthenticationState::Waiting {
        prompt: None,
        retry_after: None,
    };
    repository.save_authentication_step(command).await.unwrap();
    assert_eq!(
        repository
            .load_authentication_session(successor)
            .await
            .unwrap()
            .unwrap()
            .provider_authentication_id,
        "provider-authentication"
    );
    assert!(
        !repository
            .load_authentication_session(authentication_id)
            .await
            .unwrap()
            .unwrap()
            .active
    );
    assert_eq!(
        repository
            .load_connection(CONNECTION_ID)
            .await
            .unwrap()
            .unwrap()
            .secret_revision,
        0
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn discovery_preserves_source_choices_and_leaves_new_sources_unselected() {
    use trakkin::services::connections::{CreateConnection, PublishConnectionSnapshot};
    use trakkin_provider_sdk::control::model::{
        AccountSnapshot, DiscoverSourcesResult, Key, OpenConnectionResult, SourceAvailability,
        SourceSnapshot, Term,
    };
    let directory = prepared_directory().await;
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let repository =
        PostgresConnectionRepository::new(database.pool(), ConnectionMasterKey::new([7; 32]));
    repository
        .store_connection(CreateConnection {
            user_id: OWNER_ID,
            connection_id: CONNECTION_ID,
            provider_id: "fixture".into(),
            display_name: "Home Library".into(),
            settings: Vec::new(),
            secrets: Vec::new(),
            created_at: timestamp(0),
        })
        .await
        .unwrap();
    let created = repository.get_connection_summary(CONNECTION_ID).await;
    let checks = created.unwrap().unwrap().checks;
    assert!(checks.follow);
    assert_eq!(checks.timer.as_deref(), Some("46 17 * * *"));
    let account_key = Key {
        namespace: "fixture".into(),
        value: "account".into(),
    };
    let anime = SourceSnapshot {
        key: Key::new("fixture", "anime"),
        account_key: account_key.clone(),
        display_name: "Anime".into(),
        icon: None,
        kind: Term {
            namespace: "fixture".into(),
            name: "library".into(),
        },
        availability: SourceAvailability::Available,
    };
    let mut snapshot = PublishConnectionSnapshot {
        connection_id: CONNECTION_ID,
        expected_artifact: None,
        discovery_id: None,
        opened: OpenConnectionResult {
            accounts: vec![AccountSnapshot {
                key: account_key,
                display_name: "Alex".into(),
            }],
            icon: None,
        },
        discovered: DiscoverSourcesResult {
            sources: vec![anime.clone()],
        },
        published_at: timestamp(1),
    };
    repository
        .publish_connection_snapshot(snapshot.clone())
        .await
        .unwrap();
    let initial = repository
        .list_connection_sources(CONNECTION_ID)
        .await
        .unwrap();
    assert_eq!(initial.len(), 1);
    assert!(!initial[0].included);
    let anime_id = initial[0].source_id;
    assert!(!initial[0].icon);
    repository
        .select_connection_sources(
            CONNECTION_ID,
            SourceSelection {
                source_ids: vec![anime_id],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let pool = database.pool();
    let scope = || {
        sqlx::query_as::<_, (i64, uuid::Uuid)>(
            "SELECT execution_revision, callback_key FROM connections WHERE id = $1",
        )
        .bind(CONNECTION_ID)
        .fetch_one(&pool)
    };
    let initial_scope = scope().await.unwrap();
    repository
        .publish_connection_snapshot(snapshot.clone())
        .await
        .unwrap();
    assert_eq!(scope().await.unwrap(), initial_scope);
    let mut movies = anime;
    movies.key.value = "movies".into();
    movies.display_name = "Movies".into();
    snapshot.opened.icon = Some("avatar".into());
    snapshot.discovered.sources[0].display_name = "Anime renamed".into();
    snapshot.discovered.sources[0].icon = Some("composite".into());
    snapshot.discovered.sources.push(movies);
    snapshot.published_at = timestamp(2);
    let store = ConnectionDiscoveryStore::new(database.pool());
    let user_id = OWNER_ID;
    let cancelled = uuid::Uuid::new_v4();
    store
        .enqueue(user_id, CONNECTION_ID, cancelled, None)
        .await
        .unwrap();
    assert_eq!(store.claim().await.unwrap().unwrap().id, cancelled);
    store
        .cancel(user_id, CONNECTION_ID, cancelled)
        .await
        .unwrap();
    snapshot.discovery_id = Some(cancelled);
    assert!(matches!(
        repository
            .publish_connection_snapshot(snapshot.clone())
            .await,
        Err(trakkin::storage::connections::ConnectionPersistenceError::DiscoveryOwnershipLost)
    ));
    store.finish(cancelled, None).await.unwrap();
    let successor = uuid::Uuid::new_v4();
    store
        .enqueue(user_id, CONNECTION_ID, successor, None)
        .await
        .unwrap();
    assert_eq!(store.claim().await.unwrap().unwrap().id, successor);
    assert!(matches!(
        repository
            .publish_connection_snapshot(snapshot.clone())
            .await,
        Err(trakkin::storage::connections::ConnectionPersistenceError::DiscoveryOwnershipLost)
    ));
    snapshot.discovery_id = Some(successor);
    repository
        .publish_connection_snapshot(snapshot.clone())
        .await
        .unwrap();
    store.finish(successor, None).await.unwrap();
    snapshot.discovery_id = None;
    let rediscovered = repository
        .list_connection_sources(CONNECTION_ID)
        .await
        .unwrap();
    assert_eq!(rediscovered.len(), 2);
    assert_ne!(scope().await.unwrap().1, initial_scope.1);
    let connections = repository.directory(OWNER_ID).await.unwrap();
    assert!(connections[0].icon);
    assert!(!connections[0].provider_icon);
    assert!(
        rediscovered
            .iter()
            .any(|source| source.source_id == anime_id
                && source.included
                && source.icon
                && source.display_name == "Anime renamed")
    );
    assert!(
        rediscovered
            .iter()
            .any(|source| source.display_name == "Movies" && !source.included && !source.icon)
    );
    repository
        .select_connection_sources(CONNECTION_ID, SourceSelection::default())
        .await
        .unwrap();
    repository
        .publish_connection_snapshot(snapshot.clone())
        .await
        .unwrap();
    assert!(
        repository
            .list_connection_sources(CONNECTION_ID)
            .await
            .unwrap()
            .iter()
            .all(|source| !source.included)
    );
    let movies_id = rediscovered
        .iter()
        .find(|source| source.display_name == "Movies")
        .unwrap()
        .source_id;
    repository
        .select_connection_sources(
            CONNECTION_ID,
            SourceSelection {
                source_ids: vec![movies_id],
                scan: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let scans = trakkin::storage::catalog::CatalogStore::new(pool.clone());
    assert_eq!(scans.claim().await.unwrap().unwrap().source_id, movies_id);
    assert!(scans.claim().await.unwrap().is_none());
    let mut without_movies = snapshot.clone();
    without_movies
        .discovered
        .sources
        .retain(|source| source.display_name != "Movies");
    repository
        .publish_connection_snapshot(without_movies)
        .await
        .unwrap();
    repository
        .select_connection_sources(
            CONNECTION_ID,
            SourceSelection {
                source_ids: vec![anime_id],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    repository
        .publish_connection_snapshot(snapshot.clone())
        .await
        .unwrap();
    assert!(
        repository
            .list_connection_sources(CONNECTION_ID)
            .await
            .unwrap()
            .iter()
            .any(|source| source.source_id == movies_id && source.included)
    );
    let old_ids = rediscovered
        .iter()
        .map(|source| source.source_id)
        .collect::<Vec<_>>();
    snapshot.opened.accounts[0].key.value = "new-account".into();
    for source in &mut snapshot.discovered.sources {
        source.account_key.value = "new-account".into();
    }
    snapshot.published_at = timestamp(3);
    repository
        .publish_connection_snapshot(snapshot)
        .await
        .unwrap();
    let rebound = repository
        .list_connection_sources(CONNECTION_ID)
        .await
        .unwrap();
    assert_eq!(rebound.len(), 2);
    assert!(
        rebound
            .iter()
            .all(|source| !source.included && !old_ids.contains(&source.source_id))
    );
    let removed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sources WHERE id = any($1) AND availability = 'removed'
",
    )
    .bind(&old_ids)
    .fetch_one(&database.pool())
    .await
    .unwrap();
    assert_eq!(removed, 2);
    database.shutdown().await.unwrap();
}
