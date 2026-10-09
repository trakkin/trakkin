#[path = "../../support/launch.rs"]
mod launch;

use time::OffsetDateTime;
use trakkin::{
    adapters::{
        contract::AdapterSecret,
        provider::{
            AdapterProcessLauncher,
            library::{Gateway, ProcessGateway, SourceTarget},
        },
        sessions::ProcessSessionRegistry,
    },
    services::connections::{
        ConnectionCoordinator, ConnectionStatus, CreateConnection, InspectConnection,
        discovery::DiscoveryWorker,
    },
    services::providers::Providers,
    storage::{
        connections::{ConnectionMasterKey, PostgresConnectionRepository},
        database::DatabaseRuntime,
        discovery::ConnectionDiscoveryStore,
    },
};
use uuid::Uuid;

use super::PROVIDER;

pub(super) async fn exercise_connection() {
    let directory = tempfile::tempdir().unwrap();
    let database = DatabaseRuntime::start(directory.path()).await.unwrap();
    let pool = database.pool();
    launch::install_provider(
        directory.path(),
        PROVIDER,
        &format!("{} --provider", std::env::current_exe().unwrap().display()),
    );
    let launcher = AdapterProcessLauncher::new(Providers::new(directory.path().to_owned()));
    let connection = Uuid::new_v4();
    let repository =
        PostgresConnectionRepository::new(pool.clone(), ConnectionMasterKey::new([7; 32]));
    repository
        .store_connection(CreateConnection {
            connection_id: connection,
            provider_id: PROVIDER.into(),
            display_name: "Connection fixture".into(),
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
    let coordinator =
        ConnectionCoordinator::new(repository.clone(), launcher.clone(), sessions.clone());
    let inspect = |process: &str| InspectConnection {
        connection_id: connection,
        process_instance_id: process.into(),
    };
    coordinator
        .inspect_connection(inspect("inspect-pending"))
        .await
        .unwrap();
    assert!(sessions.is_empty());

    let discovery = ConnectionDiscoveryStore::new(pool.clone());
    let worker = DiscoveryWorker::new(
        discovery.clone(),
        ConnectionCoordinator::new(repository.clone(), launcher, sessions.clone()),
    );
    let discover = || async {
        discovery
            .enqueue(connection, Uuid::new_v4(), None)
            .await
            .unwrap();
        assert!(worker.cycle().await.unwrap());
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            repository.list_connections().await.unwrap()[0].status,
            ConnectionStatus::Ready
        );
    };
    discover().await;
    let inspection = coordinator
        .inspect_connection(inspect("inspect-ready"))
        .await
        .unwrap();
    assert!(inspection.validation.is_empty());
    assert_eq!(inspection.configured_secret_keys, ["credential"]);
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
        provider: PROVIDER.into(),
        namespace: "fixture".into(),
        key: "library".into(),
        revision: revision().await.unwrap(),
    };
    let gateway = ProcessGateway::new(sessions.clone());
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
    assert_eq!(saved.secret_revision, 1);
    assert_eq!(saved.secrets[0].value, b"refreshed");
    discover().await;
    library.revision = revision().await.unwrap();
    gateway
        .list_items(&library, Some("verify".into()), 1)
        .await
        .unwrap();
    sessions.retire_all().await.unwrap();
    database.shutdown().await.unwrap();
}
