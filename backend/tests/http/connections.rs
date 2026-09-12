#![cfg(feature = "embedded-database")]

#[path = "../support/catalog.rs"]
mod native_support;

use tempfile::tempdir;
use time::OffsetDateTime;
use trakkin::{
    adapters::{provider::AdapterProcess, sessions::ProcessSessionRegistry},
    models::value::ScalarValue,
    services::providers::Providers,
    storage::{
        connections::{ConnectionMasterKey, PostgresConnectionRepository},
        database::DatabaseRuntime,
    },
};
use uuid::Uuid;

const CONNECTION_ID: Uuid = Uuid::from_u128(1);

fn timestamp(second: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_900_000_000 + second).expect("test timestamp is valid")
}

#[tokio::test]
async fn invalid_configuration_changes_preserve_ready_connections() {
    use trakkin::{
        adapters::contract::{AdapterSecretPatch, AdapterSetting},
        error::ApplicationErrorCode,
        services::connections::*,
    };
    let (directory, database) = native_support::seeded_database().await;
    let repository =
        PostgresConnectionRepository::new(database.pool(), ConnectionMasterKey::new([7; 32]));
    let service = ConnectionService::new(
        repository.clone(),
        ProcessSessionRegistry::<AdapterProcess>::default(),
        Providers::new(directory.path().to_owned()),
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
                .reconfigure_connection(command)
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
    let reconfigure = service.reconfigure_connection(ReconfigureConnection {
        connection_id: CONNECTION_ID,
        settings: vec![AdapterSetting {
            key: "account".into(),
            value: ScalarValue::Text("another account".into()),
        }],
        secret_patches: Vec::new(),
        reconfigured_at: timestamp(1),
    });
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
async fn discovery_keeps_known_sources_and_removes_missing_ones() {
    use trakkin::services::connections::CreateConnection;
    use trakkin_provider_sdk::control::model::{Key, SourceSnapshot};
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let repository =
        PostgresConnectionRepository::new(database.pool(), ConnectionMasterKey::new([7; 32]));
    repository
        .store_connection(CreateConnection {
            connection_id: CONNECTION_ID,
            provider_id: "fixture".into(),
            display_name: "Home Library".into(),
            settings: Vec::new(),
            secrets: Vec::new(),
            created_at: timestamp(0),
        })
        .await
        .unwrap();
    let source = |key: &str, display_name: &str| SourceSnapshot {
        key: Key::new("fixture", key),
        display_name: display_name.to_owned(),
    };
    let record = async |sources: &[SourceSnapshot]| {
        repository
            .record_sources(CONNECTION_ID, sources)
            .await
            .unwrap();
        repository.list_sources(CONNECTION_ID).await.unwrap()
    };
    let anime = record(&[source("anime", "Anime")]).await.remove(0);
    let both = [source("anime", "Anime renamed"), source("movies", "Movies")];
    let sources = record(&both).await;
    assert_eq!(sources[0].id, anime.id);
    assert_eq!(sources[0].display_name, "Anime renamed");
    let movies = &sources[1];
    let without_movies = record(&both[..1]).await;
    assert_eq!(without_movies.len(), 1);
    let returned = record(&both).await;
    assert_eq!(returned[1].id, movies.id);
    database.shutdown().await.unwrap();
}
