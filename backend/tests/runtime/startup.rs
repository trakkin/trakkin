#![cfg(feature = "embedded-database")]

use tempfile::tempdir;
use trakkin::{
    Application, Configuration,
    storage::{database::DatabaseRuntime, discovery::ConnectionDiscoveryStore},
};
use uuid::Uuid;

#[tokio::test]
async fn startup_fails_interrupted_discovery() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = ConnectionDiscoveryStore::new(database.pool());
    let connections = [Uuid::from_u128(1), Uuid::from_u128(2)];
    for connection in connections {
        sqlx::query(
            "INSERT INTO connections (
    id, provider_id, display_name, status, created_at, updated_at
) VALUES (
    $1,
    'fixture',
    'Fixture',
    'pending',
    CURRENT_TIMESTAMP,
    CURRENT_TIMESTAMP
)
",
        )
        .bind(connection)
        .execute(&database.pool())
        .await
        .unwrap();
        store.enqueue(connection, Uuid::new_v4()).await.unwrap();
    }
    store.claim().await.unwrap().unwrap();
    database.shutdown().await.unwrap();
    let application = Application::start(Configuration {
        data_directory: directory.path().to_owned(),
        database_url: None,
        provider_directory: directory.path().join("providers"),
    })
    .await
    .unwrap();
    for connection in connections {
        let interrupted = application
            .discovery
            .latest(connection)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(interrupted.status, "failed");
        assert!(interrupted.error.is_some());
    }
    assert!(application.discovery.claim().await.unwrap().is_none());
    application.shutdown().await.unwrap();
}
