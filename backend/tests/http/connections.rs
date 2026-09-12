#![cfg(feature = "embedded-database")]

#[path = "../support/catalog.rs"]
mod native_support;

use std::collections::BTreeMap;

use tempfile::tempdir;
use time::OffsetDateTime;
use trakkin::{
    adapters::{provider::AdapterProcess, sessions::ProcessSessionRegistry},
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
async fn a_changed_configuration_replaces_the_stored_settings() {
    use trakkin::services::connections::*;
    let (directory, database) = native_support::seeded_database().await;
    let repository =
        PostgresConnectionRepository::new(database.pool(), ConnectionMasterKey::new([7; 32]));
    let service = ConnectionService::new(
        repository.clone(),
        ProcessSessionRegistry::<AdapterProcess>::default(),
        Providers::new(directory.path().to_owned()),
    );
    let settings = BTreeMap::from([("account".to_owned(), "another account".to_owned())]);
    let reconfigure = service.reconfigure_connection(ReconfigureConnection {
        connection_id: CONNECTION_ID,
        settings: settings.clone(),
        secret_patches: BTreeMap::new(),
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
        settings
    );
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn discovery_keeps_known_sources_and_removes_missing_ones() {
    use trakkin::services::connections::CreateConnection;
    use trakkin_provider_sdk::Source;
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let repository =
        PostgresConnectionRepository::new(database.pool(), ConnectionMasterKey::new([7; 32]));
    repository
        .store_connection(CreateConnection {
            connection_id: CONNECTION_ID,
            provider_id: "fixture".into(),
            display_name: "Home Library".into(),
            settings: BTreeMap::new(),
            secrets: BTreeMap::new(),
            created_at: timestamp(0),
        })
        .await
        .unwrap();
    let source = |key: &str, display_name: &str| Source {
        key: key.to_owned(),
        display_name: display_name.to_owned(),
    };
    let record = async |sources: &[Source]| {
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
