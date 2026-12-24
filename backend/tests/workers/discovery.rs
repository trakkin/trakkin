use trakkin::{
    models::auth::OWNER_ID,
    storage::{
        database::DatabaseRuntime,
        discovery::{ConnectionDiscoveryStore, DiscoveryError},
    },
};
use uuid::Uuid;

use crate::support::database::prepared_directory;

#[tokio::test]
async fn requests_coalesce_claims_are_exclusive_and_cancellation_is_scoped() {
    let directory = prepared_directory().await;
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let store = ConnectionDiscoveryStore::new(database.pool());
    let a = Uuid::from_u128(1);
    let b = Uuid::from_u128(2);
    for id in [a, b] {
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
        .bind(id)
        .bind(OWNER_ID)
        .execute(&database.pool())
        .await
        .unwrap();
    }
    let first = store
        .enqueue(OWNER_ID, a, Uuid::new_v4(), None)
        .await
        .unwrap();
    assert_eq!(
        store
            .enqueue(OWNER_ID, a, Uuid::new_v4(), None)
            .await
            .unwrap()
            .id,
        first.id
    );
    let second = store
        .enqueue(OWNER_ID, b, Uuid::new_v4(), None)
        .await
        .unwrap();
    let (one, two) = tokio::join!(store.claim(), store.claim());
    assert_ne!(one.unwrap().unwrap().id, two.unwrap().unwrap().id);
    assert!(store.claim().await.unwrap().is_none());
    assert!(matches!(
        store.cancel(OWNER_ID, b, first.id).await,
        Err(DiscoveryError::NotFound)
    ));
    assert_eq!(
        store.cancel(OWNER_ID, a, first.id).await.unwrap().status,
        "cancelling"
    );
    let cancelled = store.finish(first.id, None).await.unwrap();
    assert_eq!(cancelled.status, "cancelled");
    assert!(cancelled.terminal);
    let failed = store
        .finish(second.id, Some("safe provider failure"))
        .await
        .unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.error.as_deref(), Some("safe provider failure"));
    let replacement = store
        .enqueue(OWNER_ID, a, Uuid::new_v4(), None)
        .await
        .unwrap();
    assert_ne!(replacement.id, first.id);
    assert!(matches!(
        store.cancel(OWNER_ID, a, first.id).await,
        Err(DiscoveryError::NotFound)
    ));
    assert_eq!(
        store
            .cancel(OWNER_ID, a, replacement.id)
            .await
            .unwrap()
            .status,
        "cancelled"
    );
    assert!(store.claim().await.unwrap().is_none());
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn discovery_preserves_request_provenance() {
    let directory = prepared_directory().await;
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let connection = Uuid::new_v4();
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
    let store = ConnectionDiscoveryStore::new(database.pool());
    let request = Uuid::new_v4();
    store
        .enqueue(OWNER_ID, connection, Uuid::new_v4(), Some(request))
        .await
        .unwrap();
    assert_eq!(
        store.claim().await.unwrap().unwrap().request_id,
        Some(request)
    );
    database.shutdown().await.unwrap();
}
