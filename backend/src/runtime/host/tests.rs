use std::{fs, os::unix::fs::PermissionsExt, time::Duration};

use sqlx::postgres::PgPoolOptions;
use tokio::{
    net::TcpListener,
    time::{sleep, timeout},
};
use uuid::Uuid;

use super::*;
use crate::{
    models::{auth::ADMIN_ID, connections::DiscoveryStatus},
    testing::{TestDatabase, connections, providers},
};

async fn run(host: Host, directory: &std::path::Path) -> RunningHost {
    let auth = AuthConfig::default();
    let instance = host.instance(PublicUrl::default(), None, &auth).await;
    let runtime = directory.join("runtime");
    let key = ConnectionMasterKey::new([0; 32]);
    let started = host.into_runtime(directory, runtime, key, auth, instance.unwrap());
    started.await.unwrap()
}

#[tokio::test]
async fn a_stalled_provider_delays_neither_the_start_nor_other_connections() {
    let database = TestDatabase::create().await;
    let pool = &database.pool;
    let started = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = started.local_addr().unwrap().port();
    let script = format!("#!/bin/bash\nexec 3<>/dev/tcp/127.0.0.1/{port}\nread -r <&3\n");
    let source = Uuid::new_v4();
    let artifact = providers::seed(pool, source, "slow", script.as_bytes()).await;
    let artifacts = database.path().join("providers/artifacts");
    let directory = artifacts.join(artifact.to_string());
    fs::create_dir_all(&directory).unwrap();
    let executable = directory.join("provider");
    fs::write(&executable, &script).unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).unwrap();

    let host = Host::connect(&database.url(), OffsetDateTime::now_utc()).await;
    let host = host.unwrap();
    let discovery = host.discovery().clone();
    let slow = format!("{source}/slow");
    let [first, unavailable, second, queued, pending] = [1, 2, 3, 4, 5].map(Uuid::from_u128);
    for (connection, provider, status) in [
        (first, slow.as_str(), "ready"),
        (unavailable, "missing", "ready"),
        (second, slow.as_str(), "ready"),
        (queued, slow.as_str(), "ready"),
        (pending, slow.as_str(), "pending"),
    ] {
        connections::seed(pool, ADMIN_ID, connection, provider, status).await;
    }
    for (order, connection) in [(0.0, first), (1.0, unavailable), (2.0, second)] {
        let job = discovery.queue(ADMIN_ID, connection, None);
        sqlx::query(
            "UPDATE connection_discoveries SET created_at = to_timestamp($2) WHERE id = $1",
        )
        .bind(job.await.unwrap().id)
        .bind(order)
        .execute(pool)
        .await
        .unwrap();
    }
    let existing = discovery.latest(first).await.unwrap().unwrap();
    let running = timeout(Duration::from_secs(4), run(host, database.path())).await;
    let running = running.unwrap();
    let recovered = async {
        let _providers = [
            started.accept().await.unwrap(),
            started.accept().await.unwrap(),
        ];
        let status = async |connection| discovery.latest(connection).await.unwrap().unwrap().status;
        while status(first).await != DiscoveryStatus::Running
            || status(unavailable).await != DiscoveryStatus::Failed
            || status(second).await != DiscoveryStatus::Running
        {
            sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(status(queued).await, DiscoveryStatus::Queued);
    };
    timeout(Duration::from_secs(4), recovered).await.unwrap();
    let current = discovery.latest(first).await.unwrap().unwrap();
    assert_eq!(current.id, existing.id);
    assert!(discovery.latest(pending).await.unwrap().is_none());
    running.shutdown().await.unwrap();
}

#[tokio::test]
async fn shutdown_closes_the_database_even_when_another_cleanup_fails() {
    let database = TestDatabase::create().await;
    let host = Host::connect(&database.url(), OffsetDateTime::now_utc()).await;
    let mut host = host.unwrap();
    let pool = host.database.pool();
    let closed = PgPoolOptions::new().connect_lazy("postgres://localhost/trakkin");
    let closed = closed.unwrap();
    closed.close().await;
    host.discovery = DiscoveryStore::new(closed);
    let running = run(host, database.path()).await;
    assert!(!pool.is_closed());
    let stopped = running.shutdown().await;
    assert!(matches!(stopped, Err(HostError::Discovery(_))));
    assert!(pool.is_closed());
}
