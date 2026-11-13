#![cfg(feature = "embedded-database")]

use tempfile::tempdir;
use time::OffsetDateTime;
use trakkin::{
    models::auth::OWNER_ID,
    runtime::host::Host,
    storage::{database::DatabaseRuntime, discovery::ConnectionDiscoveryStore},
};
use uuid::Uuid;

#[tokio::test]
async fn startup_requeues_interrupted_discovery_and_preserves_cancellation() {
    let directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = ConnectionDiscoveryStore::new(database.pool());
    let connections = [Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3)];
    for connection in connections {
        sqlx::query(
            "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES (
    $1,
    $2,
    'fixture',
    'Fixture',
    'pending',
    CURRENT_TIMESTAMP,
    CURRENT_TIMESTAMP
)
",
        )
        .bind(connection)
        .bind(OWNER_ID)
        .execute(&database.pool())
        .await
        .unwrap();
        store
            .enqueue(OWNER_ID, connection, Uuid::new_v4(), None)
            .await
            .unwrap();
    }
    let first = store.claim().await.unwrap().unwrap();
    let second = store.claim().await.unwrap().unwrap();
    store
        .cancel(OWNER_ID, second.connection_id, second.id)
        .await
        .unwrap();
    database.shutdown().await.unwrap();
    let host = Host::start(directory.path(), OffsetDateTime::now_utc())
        .await
        .unwrap();
    assert_eq!(
        host.discovery()
            .get_for_user(OWNER_ID, first.connection_id)
            .await
            .unwrap()
            .unwrap()
            .status,
        "queued"
    );
    assert_eq!(
        host.discovery()
            .get_for_user(OWNER_ID, second.connection_id)
            .await
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
    assert_eq!(
        host.discovery().claim().await.unwrap().unwrap().id,
        first.id
    );
    host.shutdown().await.unwrap();
}
