use trakkin_provider_sdk::control::SecretValue;
#[expect(dead_code, reason = "This program only needs some of the helpers.")]
#[path = "../../support/database.rs"]
mod database;
#[expect(dead_code, reason = "This program only needs some of the helpers.")]
#[path = "../../support/providers.rs"]
mod providers;

use std::time::Duration;

use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixListener,
};
use trakkin::{
    adapters::{
        provider::{
            ProviderLauncher,
            library::{Gateway, ProcessGateway, SourceTarget},
        },
        sessions::ProcessSessionRegistry,
    },
    error::ApplicationErrorCode,
    models::connections::{
        ConnectionStatus, ContinueAuthentication, CreateConnection, StartAuthentication,
    },
    models::{
        auth::ADMIN_ID,
        providers::{
            ProviderFuture, ProviderLaunchError, ProviderLaunchResolver, ProviderLaunchTarget,
        },
    },
    services::connections::{ConnectionCoordinator, DiscoveryWorker},
    storage::{
        connections::{ConnectionMasterKey, ConnectionStore},
        discovery::DiscoveryStore,
    },
};
use trakkin_provider_sdk::control::{ConfigurationValue, ScalarValue};
use uuid::Uuid;

use super::PROVIDER;

#[derive(Clone)]
pub(super) struct FixtureResolver(pub(super) ProviderLaunchTarget);

impl ProviderLaunchResolver for FixtureResolver {
    fn resolve_provider(&self, provider: &str) -> ProviderFuture<'_, ProviderLaunchTarget> {
        let target = if self.0.provider_id == provider {
            Ok(self.0.clone())
        } else {
            Err(ProviderLaunchError::NotInstalled(provider.to_owned()))
        };
        Box::pin(async move { target })
    }
}

pub(super) async fn exercise_authentication_admission() {
    let database = database::TestDatabase::create().await;
    let (pool, directory) = (&database.pool, database.path());
    let program = std::env::current_exe().unwrap();
    let target = providers::seed_executable(pool, directory, PROVIDER, program).await;
    let user_id = ADMIN_ID;
    let connection = Uuid::new_v4();
    let repository = ConnectionStore::new(pool.clone(), ConnectionMasterKey::new([7; 32]));
    repository
        .create(CreateConnection {
            user_id,
            connection_id: connection,
            provider_id: target.provider_id.clone(),
            display_name: "Authentication fixture".into(),
            settings: vec![],
            secrets: vec![SecretValue {
                key: "credential".into(),
                value: b"original".to_vec(),
            }],
        })
        .await
        .unwrap();
    let sessions = ProcessSessionRegistry::new(pool.clone());
    let coordinator = ConnectionCoordinator::new(
        repository.clone(),
        ProviderLauncher::new(FixtureResolver(target.clone())),
        sessions.clone(),
    );
    let start = || {
        let id = Uuid::new_v4();
        let at = OffsetDateTime::now_utc();
        StartAuthentication {
            authentication_id: id,
            connection_id: connection,
            process_instance_id: id.to_string(),
            method: "fixture".into(),
            values: vec![],
            expires_at: at + time::Duration::MINUTE,
        }
    };
    let continue_auth = |id, mode: &str| {
        let at = OffsetDateTime::now_utc();
        ContinueAuthentication {
            authentication_id: id,
            connection_id: connection,
            values: vec![ConfigurationValue {
                key: mode.into(),
                value: ScalarValue::Text("fixture".into()),
            }],
            expires_at: at + time::Duration::MINUTE,
        }
    };
    let command = start();
    let first_id = command.authentication_id;
    let first = coordinator
        .start_authentication(user_id, command)
        .await
        .unwrap();
    assert!(first.state.is_active());
    assert_eq!(
        coordinator
            .cancel_authentication(Uuid::new_v4(), connection, first_id)
            .await
            .unwrap_err()
            .code,
        ApplicationErrorCode::ConnectionNotFound,
    );
    assert_eq!(
        coordinator
            .start_authentication(user_id, start())
            .await
            .unwrap_err()
            .code,
        ApplicationErrorCode::ConnectionBusy,
    );

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE providers IN ACCESS EXCLUSIVE MODE\n")
        .execute(&mut *blocker)
        .await
        .unwrap();
    tokio::select! {
        result = coordinator.cancel_authentication(user_id, connection, first_id) => {
            panic!("authentication must wait for provider admission: {result:?}");
        }
        _ = wait_for_table_lock(pool, "providers") => {}
    }
    assert_eq!(
        sessions.len(),
        1,
        "pre-dispatch cancellation lost the active process"
    );
    blocker.rollback().await.unwrap();

    assert_eq!(
        coordinator
            .continue_authentication(user_id, continue_auth(first_id, "reject"))
            .await
            .unwrap_err()
            .code,
        ApplicationErrorCode::ProviderRateLimited,
    );
    let continued = coordinator
        .continue_authentication(user_id, continue_auth(first_id, "poll"))
        .await
        .unwrap();
    assert_eq!(continued, first);
    coordinator
        .cancel_authentication(user_id, connection, first_id)
        .await
        .unwrap();
    assert!(sessions.is_empty());
    assert!(
        !repository
            .authentication(first_id)
            .await
            .unwrap()
            .unwrap()
            .active
    );

    let command = start();
    let interrupted = command.authentication_id;
    coordinator
        .start_authentication(user_id, command)
        .await
        .unwrap();
    let dispatched = UnixListener::bind(directory.join("authentication-dispatched")).unwrap();
    tokio::select! {
        result = coordinator.continue_authentication(user_id, continue_auth(interrupted, "interrupt")) => {
            panic!("provider withholds the dispatched authentication reply: {result:?}");
        }
        result = dispatched.accept() => { result.unwrap(); }
    }
    assert!(
        sessions.is_empty(),
        "uncertain authentication must not be reused"
    );
    let command = start();
    let stale = command.authentication_id;
    coordinator
        .start_authentication(user_id, command)
        .await
        .unwrap();
    assert_eq!(
        coordinator
            .continue_authentication(user_id, continue_auth(interrupted, "poll"))
            .await
            .unwrap_err()
            .code,
        ApplicationErrorCode::AuthenticationSessionUnavailable,
    );
    assert_eq!(
        sessions.len(),
        1,
        "an old authentication cannot take its replacement"
    );
    sqlx::query(
        "WITH installation AS (
    INSERT INTO provider_installations (
        artifact_id, provider_id, version, platform, index_digest,
        binary_digest, metadata, automatic, installed_at
    )
    SELECT
        gen_random_uuid() AS artifact_id, provider_id, version, platform,
        index_digest, binary_digest, metadata, automatic, installed_at
    FROM provider_installations
    WHERE artifact_id = $1
    RETURNING artifact_id, provider_id
)

UPDATE providers SET artifact_id = installation.artifact_id
FROM installation WHERE providers.provider_id = installation.provider_id
",
    )
    .bind(target.artifact_id)
    .execute(pool)
    .await
    .unwrap();
    assert_eq!(
        coordinator
            .continue_authentication(user_id, continue_auth(stale, "poll"))
            .await
            .unwrap_err()
            .code,
        ApplicationErrorCode::ProviderConflict,
    );
    assert!(sessions.is_empty());
    sqlx::query("UPDATE providers SET artifact_id = $1 WHERE provider_id = $2")
        .bind(target.artifact_id)
        .bind(&target.provider_id)
        .execute(pool)
        .await
        .unwrap();

    let discovery = DiscoveryStore::new(pool.clone());
    let worker = DiscoveryWorker::new(
        discovery.clone(),
        ConnectionCoordinator::new(
            repository.clone(),
            ProviderLauncher::new(FixtureResolver(target.clone())),
            sessions.clone(),
        ),
    );
    discovery.queue(user_id, connection, None).await.unwrap();
    assert!(worker.discover_next().await.unwrap());
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        repository.connections().await.unwrap()[0].status,
        ConnectionStatus::Ready
    );
    let inspection = coordinator
        .inspect(user_id, connection, "inspect-ready".into())
        .await
        .unwrap();
    assert!(inspection.problems.is_empty());
    assert_eq!(inspection.configured_secret_keys, ["credential"]);
    assert_eq!(sessions.len(), 1);

    let command = start();
    let authentication = command.authentication_id;
    coordinator
        .start_authentication(user_id, command)
        .await
        .unwrap();
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE connection_secret_bindings IN SHARE MODE")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let continuing =
        coordinator.continue_authentication(user_id, continue_auth(authentication, "complete"));
    let (result, ()) = tokio::join!(continuing, async {
        let pid = wait_for_table_lock(pool, "connection_secret_bindings").await;
        assert_eq!(
            repository.connections().await.unwrap()[0].status,
            ConnectionStatus::Ready,
        );
        let cancelled: bool = sqlx::query_scalar("SELECT pg_cancel_backend($1)")
            .bind(pid)
            .fetch_one(pool)
            .await
            .unwrap();
        assert!(cancelled);
    });
    result.unwrap_err();
    blocker.rollback().await.unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(
        repository.connections().await.unwrap()[0].status,
        ConnectionStatus::Ready
    );
    assert_eq!(
        repository
            .stored(connection)
            .await
            .unwrap()
            .unwrap()
            .secrets[0]
            .value,
        b"original"
    );
    assert!(
        repository
            .authentication(authentication)
            .await
            .unwrap()
            .unwrap()
            .active
    );

    let recovered = discovery.queue(user_id, connection, None).await.unwrap();
    assert!(worker.discover_next().await.unwrap());
    assert_eq!(
        repository.connections().await.unwrap()[0].status,
        ConnectionStatus::Ready
    );
    assert_eq!(sessions.len(), 1);

    let command = start();
    let authentication = command.authentication_id;
    coordinator
        .start_authentication(user_id, command)
        .await
        .unwrap();
    let failed_retirements = [
        directory.join(format!("fail-retirement-discovery-{}", recovered.id)),
        directory.join(format!("fail-retirement-{}", authentication)),
    ]
    .map(|path| UnixListener::bind(path).unwrap());
    let completed = coordinator
        .continue_authentication(user_id, continue_auth(authentication, "complete"))
        .await
        .unwrap();
    assert_eq!(completed.state.name(), "completed");
    for failure in failed_retirements {
        tokio::time::timeout(Duration::from_secs(1), failure.accept())
            .await
            .unwrap()
            .unwrap();
    }
    assert!(sessions.is_empty());
    assert_eq!(
        repository
            .stored(connection)
            .await
            .unwrap()
            .unwrap()
            .secrets[0]
            .value,
        b"replacement"
    );
    discovery.queue(user_id, connection, None).await.unwrap();
    assert!(worker.discover_next().await.unwrap());
    assert_eq!(
        repository.connections().await.unwrap()[0].status,
        ConnectionStatus::Ready
    );
    assert_eq!(sessions.len(), 1);
    let source: Uuid = sqlx::query_scalar(
        "UPDATE sources SET included = TRUE WHERE connection_id = $1 RETURNING id",
    )
    .bind(connection)
    .fetch_one(pool)
    .await
    .unwrap();
    let revision = || {
        sqlx::query_scalar::<_, i64>("SELECT execution_revision FROM connections WHERE id = $1")
            .bind(connection)
            .fetch_one(pool)
    };
    let mut library = SourceTarget {
        id: source,
        connection,
        provider: target.provider_id.clone(),
        artifact: sessions
            .active_artifact(&target.provider_id)
            .await
            .unwrap()
            .unwrap(),
        namespace: "fixture".into(),
        key: "library".into(),
        revision: revision().await.unwrap(),
    };
    let gateway = ProcessGateway::new(sessions.clone());
    let barrier = UnixListener::bind(directory.join("refresh-race")).unwrap();
    coordinator
        .start_authentication(
            user_id,
            StartAuthentication {
                method: "race".into(),
                ..start()
            },
        )
        .await
        .unwrap();
    let (mut auth, _) = barrier.accept().await.unwrap();
    let (read, ()) = tokio::join!(
        gateway.list_items(&library, Some("race".into()), 1),
        async {
            let (mut ready, _) = barrier.accept().await.unwrap();
            assert_eq!(auth.read_u8().await.unwrap(), 1);
            assert_eq!(ready.read_u8().await.unwrap(), 1);
            auth.write_u8(1).await.unwrap();
            ready.write_u8(1).await.unwrap();
            assert_eq!(auth.read_u8().await.unwrap(), 2);
            assert_eq!(ready.read_u8().await.unwrap(), 2);
        }
    );
    read.unwrap();
    assert_eq!(
        repository
            .stored(connection)
            .await
            .unwrap()
            .unwrap()
            .secret_revision,
        2
    );
    gateway
        .list_items(&library, Some("refresh".into()), 1)
        .await
        .unwrap();
    assert_eq!(revision().await.unwrap(), library.revision);
    let restarted = ConnectionStore::new(pool.clone(), ConnectionMasterKey::new([7; 32]));
    let saved = restarted.stored(connection).await.unwrap().unwrap();
    assert_eq!(auth.read_u8().await.unwrap(), 3);
    assert_eq!(saved.secret_revision, 3);
    assert_eq!(saved.secrets[0].value, b"refreshed");
    discovery.queue(user_id, connection, None).await.unwrap();
    assert!(worker.discover_next().await.unwrap());
    library.revision = revision().await.unwrap();
    gateway
        .list_items(&library, Some("verify".into()), 1)
        .await
        .unwrap();
    sessions.retire_all().await.unwrap();
    revoke_during_preflight(pool, &target, repository).await;
    let saved = restarted.stored(connection).await.unwrap().unwrap();
    assert_eq!(saved.secret_revision, 4);
    assert_eq!(saved.secrets[0].value, b"candidate");
}

async fn revoke_during_preflight(
    pool: &PgPool,
    target: &ProviderLaunchTarget,
    repository: ConnectionStore,
) {
    use std::os::unix::fs::PermissionsExt;

    use sha2::{Digest, Sha256};
    use trakkin::{
        models::providers::{ChangeProviderRelease, ProviderRegistryApi},
        services::providers::ProviderService,
        storage::providers::ProviderStore,
    };
    let root = &target.working_directory;
    let artifacts = root.join("artifacts");
    let previous = Uuid::new_v4();
    let directory = artifacts.join(previous.to_string());
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("provider");
    assert!(
        std::process::Command::new("strip")
            .args(["--strip-all", "-o"])
            .arg(&file)
            .arg(std::env::current_exe().unwrap())
            .status()
            .unwrap()
            .success()
    );
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o500)).unwrap();
    let digest = format!(
        "sha256:{}",
        hex::encode(Sha256::digest(std::fs::read(file).unwrap()))
    );
    let version = providers::VERSION;
    let (source, platform): (Uuid, String) = sqlx::query_as(
        r#"
SELECT p.source_id, i.platform
FROM providers p JOIN provider_installations i ON i.artifact_id = p.artifact_id
WHERE p.provider_id = $1
"#,
    )
    .bind(&target.provider_id)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query(
        r#"
WITH installation AS (
    INSERT INTO provider_installations (
        artifact_id, provider_id, version, platform, index_digest,
        binary_digest, metadata, automatic, installed_at
    ) VALUES ($1, $2, $3, $4, $5, $5, $6, FALSE, current_timestamp)
)

UPDATE providers SET previous_artifact_id = $1 WHERE provider_id = $2
"#,
    )
    .bind(previous)
    .bind(&target.provider_id)
    .bind(version)
    .bind(&platform)
    .bind(&digest)
    .bind(serde_json::json!({
        "schema": trakkin_provider_release::PROVIDER_SCHEMA,
        "id": PROVIDER,
        "name": "Previous",
        "version": version,
        "platforms": [platform],
        "protocol": trakkin_provider_sdk::PROTOCOL_VERSION.to_string(),
    }))
    .execute(pool)
    .await
    .unwrap();
    let management =
        ProviderService::new(ProviderStore::new(pool.clone(), root, root.join("runtime")))
            .with_connections(repository);
    let events = UnixListener::bind(root.join("preflight")).unwrap();
    let steps = ["launched", "validated", "opened"];
    for step in steps {
        let candidate = Uuid::new_v4();
        let change = management.change_provider_release(ChangeProviderRelease {
            provider_id: target.provider_id.clone(),
            artifact_id: candidate,
            version: version.into(),
            index_digest: digest.clone(),
            changed_at: OffsetDateTime::now_utc(),
        });
        let revoke = async {
            for expected in steps {
                let (mut socket, _) = events.accept().await.unwrap();
                let mut received = String::new();
                socket.read_to_string(&mut received).await.unwrap();
                assert_eq!(received, expected);
                if received == step {
                    sqlx::query(
                        "UPDATE provider_sources SET revoked_at = current_timestamp WHERE id = $1",
                    )
                    .bind(source)
                    .execute(pool)
                    .await
                    .unwrap();
                    break;
                }
            }
        };
        tokio::pin!(change);
        tokio::select! {result=&mut change=>panic!("before {step}: {result:?}"),()=revoke=>{}}
        assert!(change.await.is_err());
        assert!(!artifacts.join(candidate.to_string()).exists());
        assert!(
            tokio::time::timeout(Duration::from_millis(20), events.accept())
                .await
                .is_err(),
            "provider continued after revocation at {step}"
        );
        let active: Uuid =
            sqlx::query_scalar("SELECT artifact_id FROM providers WHERE provider_id = $1")
                .bind(&target.provider_id)
                .fetch_one(pool)
                .await
                .unwrap();
        assert_eq!(active, target.artifact_id);
        sqlx::query("UPDATE provider_sources SET revoked_at = NULL WHERE id = $1")
            .bind(source)
            .execute(pool)
            .await
            .unwrap();
    }
}

async fn wait_for_table_lock(pool: &PgPool, table: &str) -> i32 {
    loop {
        let waiting: Option<i32> = sqlx::query_scalar(
            "SELECT pid FROM pg_locks WHERE relation = $1::regclass AND NOT granted",
        )
        .bind(table)
        .fetch_optional(pool)
        .await
        .unwrap();
        if let Some(pid) = waiting {
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
