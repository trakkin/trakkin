#[path = "../../support/launch.rs"]
mod launch;

use std::time::Duration;

use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixListener,
};
use trakkin::{
    adapters::{
        contract::AdapterSecret,
        provider::{
            AdapterProcessLauncher,
            library::{Gateway, ProcessGateway, SourceTarget},
        },
        sessions::ProcessSessionRegistry,
    },
    error::ApplicationErrorCode,
    models::{
        auth::OWNER_ID,
        providers::{
            ProviderFuture, ProviderLaunchError, ProviderLaunchResolver, ProviderLaunchTarget,
        },
    },
    services::connections::{
        CancelConnectionAuthentication, ConnectionCoordinator, ConnectionInteraction,
        ConnectionStatus, ContinueConnectionAuthentication, CreateConnection, InspectConnection,
        StartConnectionAuthentication, discovery::DiscoveryWorker,
    },
    storage::{
        connections::{ConnectionMasterKey, PostgresConnectionRepository},
        database::DatabaseRuntime,
        discovery::ConnectionDiscoveryStore,
    },
};
use trakkin_provider_sdk::control::model::{ConfigurationValue, ScalarValue};
use uuid::Uuid;

use super::{FIXTURE_EXECUTABLE, PROVIDER};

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
    let directory = tempfile::tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let pool = database.pool();
    let target = launch::seed_provider(&pool, directory.path(), PROVIDER, FIXTURE_EXECUTABLE).await;
    let user_id = OWNER_ID;
    let connection = Uuid::new_v4();
    let repository =
        PostgresConnectionRepository::new(pool.clone(), ConnectionMasterKey::new([7; 32]));
    repository
        .store_connection(CreateConnection {
            user_id,
            connection_id: connection,
            provider_id: target.provider_id.clone(),
            display_name: "Authentication fixture".into(),
            settings: vec![],
            secrets: vec![AdapterSecret {
                key: "credential".into(),
                value: b"original".to_vec(),
            }],
            created_at: OffsetDateTime::now_utc(),
        })
        .await
        .unwrap();
    let sessions = ProcessSessionRegistry::for_scope(pool.clone());
    let coordinator = ConnectionCoordinator::new(
        repository.clone(),
        AdapterProcessLauncher::new(FixtureResolver(target.clone())),
        sessions.clone(),
    );
    let start = || {
        let id = Uuid::new_v4();
        let at = OffsetDateTime::now_utc();
        StartConnectionAuthentication {
            authentication_id: id,
            connection_id: connection,
            process_instance_id: id.to_string(),
            method: "fixture".into(),
            values: vec![],
            expires_at: at + time::Duration::MINUTE,
            started_at: at,
        }
    };
    let continue_auth = |id, mode: &str| {
        let at = OffsetDateTime::now_utc();
        ContinueConnectionAuthentication {
            authentication_id: id,
            connection_id: connection,
            values: vec![ConfigurationValue {
                key: mode.into(),
                value: ScalarValue::Text("fixture".into()),
            }],
            expires_at: at + time::Duration::MINUTE,
            continued_at: at,
        }
    };
    let first = coordinator
        .start_connection_authentication(user_id, start())
        .await
        .unwrap();
    assert!(first.step.state.is_active());
    let cancel = CancelConnectionAuthentication {
        authentication_id: first.authentication_id,
        connection_id: connection,
        cancelled_at: OffsetDateTime::now_utc(),
    };
    assert_eq!(
        coordinator
            .cancel_connection_authentication(Uuid::new_v4(), cancel.clone())
            .await
            .unwrap_err()
            .code,
        ApplicationErrorCode::ConnectionNotFound,
    );
    assert_eq!(
        coordinator
            .start_connection_authentication(user_id, start())
            .await
            .unwrap_err()
            .code,
        ApplicationErrorCode::ConnectionBusy,
    );

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE provider_deployments IN ACCESS EXCLUSIVE MODE\n")
        .execute(&mut *blocker)
        .await
        .unwrap();
    tokio::select! {
        result = coordinator.cancel_connection_authentication(user_id, cancel.clone()) => {
            panic!("authentication must wait for deployment admission: {result:?}");
        }
        _ = wait_for_table_lock(&pool, "provider_deployments") => {}
    }
    assert_eq!(
        sessions.len(),
        1,
        "pre-dispatch cancellation lost the active process"
    );
    blocker.rollback().await.unwrap();

    assert_eq!(
        coordinator
            .continue_connection_authentication(
                user_id,
                continue_auth(first.authentication_id, "reject")
            )
            .await
            .unwrap_err()
            .code,
        ApplicationErrorCode::ProviderRateLimited,
    );
    let continued = coordinator
        .continue_connection_authentication(user_id, continue_auth(first.authentication_id, "poll"))
        .await
        .unwrap();
    assert_eq!(continued, first.step);
    coordinator
        .cancel_connection_authentication(user_id, cancel)
        .await
        .unwrap();
    assert!(sessions.is_empty());
    assert!(
        !repository
            .load_authentication_session(first.authentication_id)
            .await
            .unwrap()
            .unwrap()
            .active
    );

    let interrupted = coordinator
        .start_connection_authentication(user_id, start())
        .await
        .unwrap()
        .authentication_id;
    let dispatched =
        UnixListener::bind(directory.path().join("authentication-dispatched")).unwrap();
    tokio::select! {
        result = coordinator.continue_connection_authentication(user_id, continue_auth(interrupted, "interrupt")) => {
            panic!("provider withholds the dispatched authentication reply: {result:?}");
        }
        result = dispatched.accept() => { result.unwrap(); }
    }
    assert!(
        sessions.is_empty(),
        "uncertain authentication must not be reused"
    );
    let stale = coordinator
        .start_connection_authentication(user_id, start())
        .await
        .unwrap()
        .authentication_id;
    assert_eq!(
        coordinator
            .continue_connection_authentication(user_id, continue_auth(interrupted, "poll"))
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
        "UPDATE provider_deployments SET generation = generation + 1
WHERE provider_id = $1
",
    )
    .bind(&target.provider_id)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        coordinator
            .continue_connection_authentication(user_id, continue_auth(stale, "poll"))
            .await
            .unwrap_err()
            .code,
        ApplicationErrorCode::ProviderConflict,
    );
    assert!(sessions.is_empty());

    let discovery = ConnectionDiscoveryStore::new(pool.clone());
    let worker = DiscoveryWorker::new(
        discovery.clone(),
        ConnectionCoordinator::new(
            repository.clone(),
            AdapterProcessLauncher::new(FixtureResolver(target.clone())),
            sessions.clone(),
        ),
    );
    discovery
        .enqueue(user_id, connection, Uuid::new_v4(), None)
        .await
        .unwrap();
    assert!(worker.cycle().await.unwrap());
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        repository.list_connections().await.unwrap()[0].status,
        ConnectionStatus::Ready
    );
    let inspection = coordinator
        .inspect_connection(
            user_id,
            InspectConnection {
                connection_id: connection,
                process_instance_id: "inspect-ready".into(),
            },
        )
        .await
        .unwrap();
    assert!(inspection.validation.is_empty());
    assert_eq!(inspection.configured_secret_keys, ["credential"]);
    assert_eq!(sessions.len(), 1);

    let authentication = coordinator
        .start_connection_authentication(user_id, start())
        .await
        .unwrap();
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE connection_secret_bindings IN SHARE MODE")
        .execute(&mut *blocker)
        .await
        .unwrap();
    let continuing = coordinator.continue_connection_authentication(
        user_id,
        continue_auth(authentication.authentication_id, "complete"),
    );
    let (result, ()) = tokio::join!(continuing, async {
        let pid = wait_for_table_lock(&pool, "connection_secret_bindings").await;
        assert_eq!(
            repository.list_connections().await.unwrap()[0].status,
            ConnectionStatus::Ready,
        );
        let cancelled: bool = sqlx::query_scalar("SELECT pg_cancel_backend($1)")
            .bind(pid)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(cancelled);
    });
    result.unwrap_err();
    blocker.rollback().await.unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(
        repository.list_connections().await.unwrap()[0].status,
        ConnectionStatus::Ready
    );
    assert_eq!(
        repository
            .load_connection(connection)
            .await
            .unwrap()
            .unwrap()
            .secrets[0]
            .value,
        b"original"
    );
    assert!(
        repository
            .load_authentication_session(authentication.authentication_id)
            .await
            .unwrap()
            .unwrap()
            .active
    );

    let recovered = discovery
        .enqueue(user_id, connection, Uuid::new_v4(), None)
        .await
        .unwrap();
    assert!(worker.cycle().await.unwrap());
    assert_eq!(
        repository.list_connections().await.unwrap()[0].status,
        ConnectionStatus::Ready
    );
    assert_eq!(sessions.len(), 1);

    let authentication = coordinator
        .start_connection_authentication(user_id, start())
        .await
        .unwrap();
    let failed_retirements = [
        directory
            .path()
            .join(format!("fail-retirement-discovery-{}", recovered.id)),
        directory.path().join(format!(
            "fail-retirement-{}",
            authentication.authentication_id
        )),
    ]
    .map(|path| UnixListener::bind(path).unwrap());
    let completed = coordinator
        .continue_connection_authentication(
            user_id,
            continue_auth(authentication.authentication_id, "complete"),
        )
        .await
        .unwrap();
    assert_eq!(completed.state.name(), "completed");
    for failure in failed_retirements {
        tokio::time::timeout(Duration::from_secs(1), failure.accept())
            .await
            .expect("fixture did not fail retirement")
            .unwrap();
    }
    assert!(sessions.is_empty());
    assert_eq!(
        repository
            .load_connection(connection)
            .await
            .unwrap()
            .unwrap()
            .secrets[0]
            .value,
        b"replacement"
    );
    discovery
        .enqueue(user_id, connection, Uuid::new_v4(), None)
        .await
        .unwrap();
    assert!(worker.cycle().await.unwrap());
    assert_eq!(
        repository.list_connections().await.unwrap()[0].status,
        ConnectionStatus::Ready
    );
    assert_eq!(sessions.len(), 1);
    let source: Uuid = sqlx::query_scalar(
        "UPDATE sources SET included = TRUE WHERE connection_id = $1 RETURNING id",
    )
    .bind(connection)
    .fetch_one(&pool)
    .await
    .unwrap();
    let revision = || {
        sqlx::query_scalar::<_, i64>("SELECT execution_revision FROM connections WHERE id = $1")
            .bind(connection)
            .fetch_one(&pool)
    };
    let mut library = SourceTarget {
        id: source,
        connection,
        provider: target.provider_id.clone(),
        deployment: sessions
            .active_deployment(&target.provider_id)
            .await
            .unwrap()
            .unwrap(),
        namespace: "fixture".into(),
        key: "library".into(),
        revision: revision().await.unwrap(),
    };
    let gateway = ProcessGateway::new(sessions.clone());
    let barrier = UnixListener::bind(directory.path().join("refresh-race")).unwrap();
    coordinator
        .start_connection_authentication(
            user_id,
            StartConnectionAuthentication {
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
            .load_connection(connection)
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
    let restarted =
        PostgresConnectionRepository::new(pool.clone(), ConnectionMasterKey::new([7; 32]));
    let saved = restarted
        .load_connection(connection)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(auth.read_u8().await.unwrap(), 3);
    assert_eq!(saved.secret_revision, 3);
    assert_eq!(saved.secrets[0].value, b"refreshed");
    discovery
        .enqueue(user_id, connection, Uuid::new_v4(), None)
        .await
        .unwrap();
    assert!(worker.cycle().await.unwrap());
    library.revision = revision().await.unwrap();
    gateway
        .list_items(&library, Some("verify".into()), 1)
        .await
        .unwrap();
    sessions.retire_all().await.unwrap();
    revoke_during_preflight(&pool, &target, repository).await;
    let saved = restarted
        .load_connection(connection)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(saved.secret_revision, 4);
    assert_eq!(saved.secrets[0].value, b"candidate");
    database.shutdown().await.unwrap();
}

async fn revoke_during_preflight(
    pool: &PgPool,
    target: &ProviderLaunchTarget,
    repository: PostgresConnectionRepository,
) {
    use std::os::unix::fs::PermissionsExt;

    use sha2::{Digest, Sha256};
    use trakkin::{
        models::providers::RollbackProvider,
        services::providers::{PostgresProviderRegistry, ProbedProviderRegistry},
    };
    let root = &target.working_directory;
    let artifacts = root.join("artifacts");
    let retained = Uuid::new_v4();
    let directory = artifacts.join(retained.to_string());
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::create_dir_all(root.join("staging")).unwrap();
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
    let version = env!("CARGO_PKG_VERSION");
    let (generation, source, platform): (i64, Uuid, String) = sqlx::query_as(
        r#"
SELECT d.generation, p.source_id, p.platform
FROM providers p JOIN provider_deployments d ON p.provider_id = d.provider_id
WHERE p.provider_id = $1
"#,
    )
    .bind(&target.provider_id)
    .fetch_one(pool)
    .await
    .unwrap();
    let metadata = serde_json::json!({
        "schema": trakkin_provider_release::PROVIDER_SCHEMA,
        "id": PROVIDER,
        "name": "Retained",
        "version": version,
        "platforms": [platform],
        "protocol": trakkin_provider_sdk::PROTOCOL_VERSION.to_string(),
    });
    sqlx::query(
        r#"
INSERT INTO provider_installations (
    artifact_id,
    provider_id,
    source_id,
    version,
    index_digest,
    binary_digest,
    metadata
) VALUES ($1, $2, $3, $4, $5, $5, $6)
"#,
    )
    .bind(retained)
    .bind(&target.provider_id)
    .bind(source)
    .bind(version)
    .bind(&digest)
    .bind(&metadata)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        r#"
INSERT INTO provider_installation_authorizations (
    artifact_id, provider_id, platform, index_digest, manifest_digest,
    metadata_digest, binary_digest, metadata
) VALUES ($1, $2, $3, $4, $4, $4, $4, $5)
"#,
    )
    .bind(retained)
    .bind(&target.provider_id)
    .bind(platform)
    .bind(&digest)
    .bind(metadata)
    .execute(pool)
    .await
    .unwrap();
    let management = ProbedProviderRegistry::new(PostgresProviderRegistry::new(
        pool.clone(),
        root,
        root.join("runtime"),
    ))
    .with_connections(repository);
    let events = UnixListener::bind(root.join("preflight")).unwrap();
    let steps = ["launched", "validated", "opened"];
    for step in steps {
        let candidate = Uuid::new_v4();
        let rollback = management.rollback(RollbackProvider {
            provider_id: target.provider_id.clone(),
            retained_artifact_id: retained,
            new_artifact_id: candidate,
            expected_generation: generation,
            recovery_reason: None,
            selected_at: OffsetDateTime::now_utc(),
        });
        let revoke = async {
            for expected in steps {
                let (mut socket, _) = events.accept().await.unwrap();
                let mut received = String::new();
                socket.read_to_string(&mut received).await.unwrap();
                assert_eq!(received, expected);
                if received == step {
                    sqlx::query(
                        "UPDATE provider_sources SET revoked_at = CURRENT_TIMESTAMP WHERE id = $1",
                    )
                    .bind(source)
                    .execute(pool)
                    .await
                    .unwrap();
                    break;
                }
            }
        };
        tokio::pin!(rollback);
        tokio::select! {result=&mut rollback=>panic!("before {step}: {result:?}"),()=revoke=>{}}
        assert!(rollback.await.is_err());
        assert!(!artifacts.join(candidate.to_string()).exists());
        assert!(
            tokio::time::timeout(Duration::from_millis(20), events.accept())
                .await
                .is_err(),
            "provider continued after revocation at {step}"
        );
        let active: Uuid = sqlx::query_scalar(
            "SELECT artifact_id FROM provider_deployments WHERE provider_id = $1",
        )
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
