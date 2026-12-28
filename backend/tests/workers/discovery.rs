use trakkin::{
    error::{ApplicationError, ApplicationErrorCode},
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
        .finish(
            second.id,
            Some(&ApplicationError::internal("safe provider failure")),
        )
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

#[tokio::test]
async fn transient_discovery_failures_back_off_across_restarts_and_allow_manual_retry() {
    use crate::support::catalog;
    let (_directory, database) = catalog::seeded_database().await;
    let pool = database.pool();
    let connection = catalog::connection_id(catalog::SOURCE);
    sqlx::query("UPDATE connections SET status = 'unavailable' WHERE id = $1")
        .bind(connection)
        .execute(&pool)
        .await
        .unwrap();
    let store = ConnectionDiscoveryStore::new(pool.clone());
    let first = store
        .enqueue(OWNER_ID, connection, Uuid::new_v4(), None)
        .await
        .unwrap();
    let failure = ApplicationError::new(ApplicationErrorCode::ProviderUnavailable, "Offline");
    for (attempt, delay) in [60_i64, 120, 240].into_iter().enumerate() {
        let job = store.claim().await.unwrap().unwrap();
        assert_eq!(job.id == first.id, attempt == 0);
        let failed = store.finish(job.id, Some(&failure)).await.unwrap();
        assert!(failed.terminal);
        store.recover().await.unwrap();
        assert!(store.claim().await.unwrap().is_none());
        let seconds: i64 = sqlx::query_scalar(
            "SELECT extract(EPOCH FROM retry_at - finished_at)::bigint
FROM connection_discoveries WHERE connection_id = $1",
        )
        .bind(connection)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(seconds, delay);
        if attempt < 2 {
            sqlx::query("UPDATE connection_discoveries SET retry_at = current_timestamp")
                .execute(&pool)
                .await
                .unwrap();
        }
    }
    let manual = store
        .enqueue(OWNER_ID, connection, Uuid::new_v4(), None)
        .await
        .unwrap();
    assert_eq!(store.claim().await.unwrap().unwrap().id, manual.id);
    store.cancel(OWNER_ID, connection, manual.id).await.unwrap();
    store.finish(manual.id, Some(&failure)).await.unwrap();
    let pending: bool = sqlx::query_scalar(
        "SELECT retry_at IS NOT NULL FROM connection_discoveries WHERE connection_id = $1",
    )
    .bind(connection)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!pending);
    database.shutdown().await.unwrap();
}

#[tokio::test]
async fn an_exited_provider_reconnects_without_replacing_an_active_discovery() {
    use crate::support::catalog;
    let (_directory, database) = catalog::seeded_database().await;
    let pool = database.pool();
    let connection = catalog::connection_id(catalog::SOURCE);
    let store = ConnectionDiscoveryStore::new(pool.clone());
    let job = store
        .enqueue(OWNER_ID, connection, Uuid::new_v4(), None)
        .await
        .unwrap();
    assert!(!store.provider_exited(connection).await.unwrap());
    assert_eq!(store.claim().await.unwrap().unwrap().id, job.id);
    store.finish(job.id, None).await.unwrap();
    assert!(store.provider_exited(connection).await.unwrap());
    assert!(!store.provider_exited(connection).await.unwrap());
    assert!(store.claim().await.unwrap().is_none());
    sqlx::query("UPDATE connection_discoveries SET retry_at = current_timestamp")
        .execute(&pool)
        .await
        .unwrap();
    let recovery = store.claim().await.unwrap().unwrap();
    assert_eq!(recovery.connection_id, connection);
    assert_ne!(recovery.id, job.id);
    database.shutdown().await.unwrap();
}
