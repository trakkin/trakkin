use time::OffsetDateTime;

use super::{AuthConfig, ConnectionMasterKey, Host, HostError, PublicUrl};
use crate::models::auth::OWNER_ID;

async fn remove_remote_sources(pool: &sqlx::PgPool) {
    sqlx::query("DELETE FROM provider_sources")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM mapping_sources WHERE kind = 'git'")
        .execute(pool)
        .await
        .unwrap();
}

#[tokio::test]
#[cfg(target_os = "linux")]
async fn startup_recovery_is_bounded_and_does_not_wait_for_slow_provider_processes() {
    use std::{os::unix::fs::PermissionsExt, time::Duration};

    use sha2::{Digest, Sha256};
    use tokio::time::{sleep, timeout};
    use uuid::Uuid;

    use crate::{
        models::providers::ProviderLaunchResolver, services::providers::PostgresProviderRegistry,
    };

    let directory = crate::testing::prepared_directory().await;
    let host = Host::start(directory.path(), OffsetDateTime::now_utc())
        .await
        .unwrap();
    let pool = host.database.pool();
    remove_remote_sources(&pool).await;
    let source = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO provider_sources (id, repository_url, trusted_at) VALUES (
    $1, 'https://127.0.0.1:1/providers', CURRENT_TIMESTAMP
)
",
    )
    .bind(source)
    .execute(&pool)
    .await
    .unwrap();
    let provider = format!("{source}/dev.trakkin.slow");
    let artifact = Uuid::new_v4();
    let artifact_dir = directory
        .path()
        .join("providers/artifacts")
        .join(artifact.to_string());
    std::fs::create_dir_all(&artifact_dir).unwrap();
    let executable = artifact_dir.join("provider");
    let starts = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = starts.local_addr().unwrap().port();
    let script = format!("#!/bin/bash\nexec 3<>/dev/tcp/127.0.0.1/{port}\nread -r <&3\n");
    std::fs::write(&executable, &script).unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o500)).unwrap();
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        arch => arch,
    };
    let platform = format!("linux/{arch}");
    sqlx::query(
        "WITH provider AS (
    INSERT INTO providers (
        provider_id, source_id, artifact_id, update_policy, updated_at
    ) VALUES ($1, $2, $3, 'manual', CURRENT_TIMESTAMP)
)

INSERT INTO provider_installations (
    artifact_id, provider_id, version, platform, index_digest, binary_digest,
    metadata, automatic, installed_at
) VALUES ($3, $1, '0.0.0', $4, $5, $5, $6, FALSE, CURRENT_TIMESTAMP)
",
    )
    .bind(&provider)
    .bind(source)
    .bind(artifact)
    .bind(&platform)
    .bind(format!("sha256:{}", hex::encode(Sha256::digest(script))))
    .bind(serde_json::json!({
        "schema": trakkin_provider_release::PROVIDER_SCHEMA,
        "protocol": trakkin_provider_sdk::PROTOCOL_VERSION.to_string(),
        "id": "dev.trakkin.slow",
        "name": "Stalled fixture",
        "version": "0.0.0",
        "platforms": [platform],
    }))
    .execute(&pool)
    .await
    .unwrap();
    let runtime_dir = directory.path().join("runtime");
    let registry = PostgresProviderRegistry::new(
        pool.clone(),
        directory.path().join("providers"),
        runtime_dir.clone(),
    );
    sqlx::query(
        "UPDATE provider_sources SET restore_quarantined = TRUE WHERE id = $1
",
    )
    .bind(source)
    .execute(&pool)
    .await
    .unwrap();
    assert!(matches!(
        registry.resolve_provider(&provider).await,
        Err(crate::models::providers::ProviderLaunchError::InvalidInstallation { reason, .. }) if reason == "provider source execution trust is not active"
    ));
    sqlx::query(
        "UPDATE provider_sources SET restore_quarantined = FALSE WHERE id = $1
",
    )
    .bind(source)
    .execute(&pool)
    .await
    .unwrap();

    registry.resolve_provider(&provider).await.unwrap();

    let [first, unavailable, second, queued, pending] = [1, 2, 3, 4, 5].map(Uuid::from_u128);
    for (id, provider, status) in [
        (first, provider.as_str(), "ready"),
        (unavailable, "missing", "ready"),
        (second, provider.as_str(), "ready"),
        (queued, provider.as_str(), "ready"),
        (pending, provider.as_str(), "pending"),
    ] {
        sqlx::query(
            "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES ($1, $2, $3, 'Fixture', $4, to_timestamp(0), to_timestamp(0))
",
        )
        .bind(id)
        .bind(OWNER_ID)
        .bind(provider)
        .bind(status)
        .execute(&pool)
        .await
        .unwrap();
    }
    let discovery = host.discovery().clone();
    let existing = discovery
        .enqueue(OWNER_ID, first, Uuid::new_v4(), None)
        .await
        .unwrap();
    for (connection, order) in [(first, 0.0), (unavailable, 1.0), (second, 2.0)] {
        discovery
            .enqueue(OWNER_ID, connection, Uuid::new_v4(), None)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE connection_discoveries SET created_at = to_timestamp($2)
WHERE connection_id = $1
",
        )
        .bind(connection)
        .bind(order)
        .execute(&pool)
        .await
        .unwrap();
    }
    let auth = AuthConfig::default();
    let instance = host
        .instance(PublicUrl::default(), None, &auth)
        .await
        .unwrap();
    let runtime = timeout(
        Duration::from_secs(4),
        host.into_runtime(
            directory.path(),
            runtime_dir,
            ConnectionMasterKey::new([0; 32]),
            auth,
            instance,
        ),
    )
    .await
    .expect("host is available before the stalled provider's bootstrap deadline")
    .unwrap();
    timeout(Duration::from_secs(4), async {
        let _providers = [
            starts.accept().await.unwrap(),
            starts.accept().await.unwrap(),
        ];
        loop {
            let first = discovery.get(first).await.unwrap().unwrap();
            let unavailable = discovery.get(unavailable).await.unwrap().unwrap();
            let second = discovery.get(second).await.unwrap().unwrap();
            if first.status == "running"
                && unavailable.status == "failed"
                && second.status == "running"
            {
                assert_eq!(first.id, existing.id);
                assert!(unavailable.error.is_some());
                assert_eq!(
                    discovery.get(queued).await.unwrap().unwrap().status,
                    "queued"
                );
                break;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("one stalled connection must not prevent another worker from handling a failure");
    assert!(discovery.get(pending).await.unwrap().is_none());
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn shutdown_closes_database_even_when_discovery_cleanup_fails() {
    let directory = crate::testing::prepared_directory().await;
    let mut host = Host::start(directory.path(), OffsetDateTime::now_utc())
        .await
        .unwrap();
    let pool = host.database.pool();
    remove_remote_sources(&pool).await;
    let failing_discovery_pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy("postgres://localhost/trakkin")
        .unwrap();
    failing_discovery_pool.close().await;
    host.discovery = super::ConnectionDiscoveryStore::new(failing_discovery_pool);
    let auth = AuthConfig::default();
    let instance = host
        .instance(PublicUrl::default(), None, &auth)
        .await
        .unwrap();
    let runtime = host
        .into_runtime(
            directory.path(),
            directory.path().join("runtime"),
            ConnectionMasterKey::new([0; 32]),
            auth,
            instance,
        )
        .await
        .unwrap();
    assert!(!pool.is_closed());
    assert!(matches!(
        runtime.shutdown().await,
        Err(HostError::Discovery(_))
    ));
    assert!(pool.is_closed());
}
