use time::OffsetDateTime;
use trakkin::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::ADMIN_ID,
    models::connections::{ConnectionDiscovery, DiscoveryStatus},
    runtime::host::Host,
    storage::{connections::ConnectionError, discovery::DiscoveryStore},
};
use uuid::Uuid;

use crate::support::{connections, database::TestDatabase};

const CONNECTIONS: [Uuid; 3] = [Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3)];

async fn open(status: &str) -> (TestDatabase, DiscoveryStore) {
    let database = TestDatabase::create().await;
    for connection in CONNECTIONS {
        connections::seed(&database.pool, ADMIN_ID, connection, "fixture", status).await;
    }
    let store = DiscoveryStore::new(database.pool.clone());
    (database, store)
}

async fn queue(store: &DiscoveryStore, connection: Uuid) -> ConnectionDiscovery {
    let job = store.queue(ADMIN_ID, connection, None);
    job.await.unwrap()
}

async fn retry_now(database: &TestDatabase) {
    sqlx::query("UPDATE connection_discoveries SET retry_at = current_timestamp WHERE terminal")
        .execute(&database.pool)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_connection_has_one_discovery_that_one_worker_runs_and_only_it_can_cancel() {
    let (_database, store) = open("pending").await;
    let [a, b, _] = CONNECTIONS;
    let request = Uuid::new_v4();
    let first = store.queue(ADMIN_ID, a, Some(request));
    let first = first.await.unwrap();
    assert_eq!(queue(&store, a).await.id, first.id);
    let second = queue(&store, b).await;
    let (one, two) = tokio::join!(store.claim_next(), store.claim_next());
    let claimed = [one, two].map(|claim| claim.unwrap().unwrap());
    assert_ne!(claimed[0].id, claimed[1].id);
    for job in claimed {
        let expected = (job.id == first.id).then_some(request);
        assert_eq!(job.request_id, expected);
    }
    assert!(store.claim_next().await.unwrap().is_none());

    let cancel = |connection, job| store.cancel(ADMIN_ID, connection, job);
    let foreign = cancel(b, first.id).await;
    assert!(matches!(foreign, Err(ConnectionError::DiscoveryReplaced)));
    assert_eq!(
        cancel(a, first.id).await.unwrap().status,
        DiscoveryStatus::Cancelling
    );
    let cancelled = store.finish(first.id, None).await.unwrap();
    assert_eq!(cancelled.status, DiscoveryStatus::Cancelled);
    assert!(cancelled.terminal);
    let failure = ApplicationError::internal("safe provider failure");
    let failed = store.finish(second.id, Some(&failure)).await.unwrap();
    assert_eq!(failed.status, DiscoveryStatus::Failed);
    assert_eq!(failed.error.as_deref(), Some("safe provider failure"));

    let replacement = queue(&store, a).await;
    assert_ne!(replacement.id, first.id);
    let replaced = cancel(a, first.id).await;
    assert!(matches!(replaced, Err(ConnectionError::DiscoveryReplaced)));
    assert_eq!(
        cancel(a, replacement.id).await.unwrap().status,
        DiscoveryStatus::Cancelled
    );
    assert!(store.claim_next().await.unwrap().is_none());
}

#[tokio::test]
async fn a_restart_queues_interrupted_discoveries_again_but_not_cancelled_ones() {
    let (database, store) = open("pending").await;
    for connection in CONNECTIONS {
        queue(&store, connection).await;
    }
    let first = store.claim_next().await.unwrap().unwrap();
    let second = store.claim_next().await.unwrap().unwrap();
    let cancelled = store.cancel(ADMIN_ID, second.connection_id, second.id);
    cancelled.await.unwrap();
    let host = Host::connect(&database.url(), OffsetDateTime::now_utc()).await;
    let host = host.unwrap();
    for (job, status) in [
        (&first, DiscoveryStatus::Queued),
        (&second, DiscoveryStatus::Cancelled),
    ] {
        let current = store.latest_for_user(ADMIN_ID, job.connection_id).await;
        assert_eq!(current.unwrap().unwrap().status, status);
    }
    assert_eq!(store.claim_next().await.unwrap().unwrap().id, first.id);
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_failed_discovery_backs_off_across_restarts_and_can_be_retried_by_hand() {
    let (database, store) = open("unavailable").await;
    let connection = CONNECTIONS[0];
    let first = queue(&store, connection).await;
    let failure = ApplicationError::new(ApplicationErrorCode::ProviderUnavailable, "Offline");
    for (attempt, delay) in [60_i64, 120, 240].into_iter().enumerate() {
        retry_now(&database).await;
        let job = store.claim_next().await.unwrap().unwrap();
        assert_eq!(job.id == first.id, attempt == 0);
        let failed = store.finish(job.id, Some(&failure)).await.unwrap();
        assert!(failed.terminal);
        store.requeue_interrupted().await.unwrap();
        assert!(store.claim_next().await.unwrap().is_none());
        let seconds = sqlx::query_scalar::<_, i64>(
            r#"
SELECT extract(EPOCH FROM retry_at - finished_at)::bigint
FROM connection_discoveries WHERE connection_id = $1
"#,
        )
        .bind(connection)
        .fetch_one(&database.pool)
        .await
        .unwrap();
        assert_eq!(seconds, delay);
    }
    let manual = queue(&store, connection).await;
    assert_eq!(store.claim_next().await.unwrap().unwrap().id, manual.id);
    let cancelled = store.cancel(ADMIN_ID, connection, manual.id).await;
    cancelled.unwrap();
    store.finish(manual.id, Some(&failure)).await.unwrap();
    let retried = sqlx::query_scalar::<_, bool>(
        "SELECT retry_at IS NOT NULL FROM connection_discoveries WHERE connection_id = $1",
    )
    .bind(connection)
    .fetch_one(&database.pool)
    .await
    .unwrap();
    assert!(!retried);
}

#[tokio::test]
async fn an_exited_provider_reconnects_once_no_discovery_is_running() {
    let (database, store) = open("ready").await;
    let connection = CONNECTIONS[0];
    let job = queue(&store, connection).await;
    assert!(!store.queue_reconnect(connection).await.unwrap());
    assert_eq!(store.claim_next().await.unwrap().unwrap().id, job.id);
    store.finish(job.id, None).await.unwrap();
    assert!(store.queue_reconnect(connection).await.unwrap());
    assert!(!store.queue_reconnect(connection).await.unwrap());
    assert!(store.claim_next().await.unwrap().is_none());
    retry_now(&database).await;
    let recovery = store.claim_next().await.unwrap().unwrap();
    assert_eq!(recovery.connection_id, connection);
    assert_ne!(recovery.id, job.id);
}
