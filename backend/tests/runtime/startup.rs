#![cfg(feature = "embedded-database")]

use tempfile::tempdir;
use trakkin::{
    runtime::host::Host,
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
        store
            .enqueue(connection, Uuid::new_v4(), None)
            .await
            .unwrap();
    }
    store.claim().await.unwrap().unwrap();
    database.shutdown().await.unwrap();
    let host = Host::start(directory.path()).await.unwrap();
    for connection in connections {
        let interrupted = host.discovery().latest(connection).await.unwrap().unwrap();
        assert_eq!(interrupted.status, "failed");
        assert!(interrupted.error.is_some());
    }
    assert!(host.discovery().claim().await.unwrap().is_none());
    host.shutdown().await.unwrap();
}
