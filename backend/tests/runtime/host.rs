#![cfg(all(feature = "embedded-database", unix))]

use std::{process::Stdio, time::Duration};

use reqwest::{RequestBuilder, StatusCode};
use serde_json::{Value, json};
use tempfile::tempdir;
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

use trakkin_mappings_corpus::testing::Repository;

mod administration;

fn host_command(directory: &std::path::Path, address: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_trakkin"));
    command
        .env("TRAKKIN_APP_BIND", address)
        .env("TRAKKIN_APP_PUBLIC_URL", format!("http://{address}"))
        .env("TRAKKIN_APP_DATA_DIR", directory)
        .env_remove("TRAKKIN_APP_PROVIDER_DIR")
        .env_remove("TRAKKIN_APP_DATABASE_URL")
        .env_remove("TRAKKIN_APP_MASTER_KEY")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    command
}

async fn status_code(request: RequestBuilder) -> StatusCode {
    request.send().await.unwrap().status()
}

async fn json_response(request: RequestBuilder) -> Value {
    let response = request.send().await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.json().await.unwrap()
}

#[tokio::test]
async fn invalid_settings_never_initialize_storage() {
    let directory = tempdir().unwrap();
    let address = available_address();
    for name in ["TRAKKIN_APP_DATABASE_URL", "TRAKKIN_APP_MASTER_KEY"] {
        let status = host_command(directory.path(), &address)
            .env(name, " ")
            .status()
            .await
            .unwrap();
        assert!(!status.success());
    }
    assert_eq!(directory.path().read_dir().unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn external_host_starts_and_stops_cleanly() {
    let directory = tempdir().expect("temporary data directory is created");
    let address = available_address();
    let child = host_command(directory.path(), &address)
        .spawn()
        .expect("fresh host process starts");
    wait_until_listening(&address).await;
    assert_eq!(
        request(&address, "GET", "/api/v1/providers", None).await,
        (200, json!([]))
    );
    let empty = request(&address, "POST", "/api/v1/mappings/sources", None).await;
    assert_eq!(empty.0, 400);
    assert_eq!(empty.1["message"], "request body is invalid");
    let unavailable = request(
        &address,
        "POST",
        "/api/v1/connections",
        Some(json!({
            "providerId": "dev.trakkin.fixture",
            "displayName": "Unavailable fixture",
            "settings": [],
            "secrets": [],
        })),
    )
    .await;
    assert_eq!(unavailable.0, 404);
    stop_host(child).await;
    assert_eq!(
        std::fs::read(directory.path().join("master.key"))
            .expect("connection master key is persisted")
            .len(),
        32
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn independent_instances_keep_keys_and_mapping_sources_separate_across_restart() {
    use std::os::unix::fs::PermissionsExt;

    let first_directory = tempdir().unwrap();
    let second_directory = tempdir().unwrap();
    let first_address = available_address();
    let first = host_command(first_directory.path(), &first_address)
        .spawn()
        .unwrap();
    wait_until_listening(&first_address).await;
    let second_address = available_address();
    let second = host_command(second_directory.path(), &second_address)
        .spawn()
        .unwrap();
    wait_until_listening(&second_address).await;

    let first_key = std::fs::read(first_directory.path().join("master.key")).unwrap();
    let second_key = std::fs::read(second_directory.path().join("master.key")).unwrap();
    assert_eq!(first_key.len(), 32);
    assert_eq!(second_key.len(), 32);
    assert_ne!(first_key, second_key);
    for directory in [&first_directory, &second_directory] {
        assert_eq!(
            std::fs::metadata(directory.path().join("master.key"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }

    let added = add_source(&first_address, "https://example.invalid/films").await;
    assert_eq!(added.0, 201);
    let first_sources = sources(&first_address).await;
    assert_eq!(first_sources[0]["displayName"], "Fixture repository");
    assert_eq!(sources(&second_address).await, json!([]));

    stop_host(first).await;
    let restarted = host_command(first_directory.path(), &first_address)
        .spawn()
        .unwrap();
    wait_until_listening(&first_address).await;
    assert_eq!(
        sources(&first_address).await[0]["id"],
        first_sources[0]["id"]
    );
    assert_eq!(
        std::fs::read(first_directory.path().join("master.key")).unwrap(),
        first_key
    );
    stop_host(second).await;
    stop_host(restarted).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn external_database_survives_host_process_kill_and_recovery() {
    use sqlx::ConnectOptions;
    use trakkin::storage::database::DatabaseRuntime;

    let database_directory = tempdir().unwrap();
    let database = DatabaseRuntime::start(database_directory.path())
        .await
        .unwrap();
    let pool = database.pool();
    let database_url = pool
        .connect_options()
        .as_ref()
        .clone()
        .username("postgres")
        .to_url_lossy()
        .to_string();
    let directory = tempdir().unwrap();
    let address = available_address();
    let mut child = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_DATABASE_URL", &database_url)
        .spawn()
        .unwrap();
    tokio::select! {
        () = wait_until_listening(&address) => {}
        status = child.wait() => panic!("external host exited before readiness: {status:?}"),
    }

    let added = add_source(&address, "https://example.invalid/films").await;
    assert_eq!(added.0, 201);
    let key = std::fs::read(directory.path().join("master.key")).unwrap();

    child.start_kill().unwrap();
    let status = timeout(Duration::from_secs(30), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(!status.success());
    assert_eq!(
        sqlx::query_scalar::<_, i32>(
            "SELECT 1
"
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        1
    );

    let restarted = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_DATABASE_URL", &database_url)
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    assert_eq!(sources(&address).await[0]["id"], added.1["id"]);
    assert_eq!(
        std::fs::read(directory.path().join("master.key")).unwrap(),
        key
    );
    assert!(!directory.path().join("postgres").exists());
    stop_host(restarted).await;
    assert_eq!(
        sqlx::query_scalar::<_, i32>(
            "SELECT 1
"
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        1
    );
    pool.close().await;
    database.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn mapping_sources_are_checked_in_the_background() {
    let directory = tempdir().unwrap();
    let repository = Repository::example();
    repository.write("mappings/a+b/12/3.trk", "a://title/1 <=> b://media/1\n");
    let revision = repository.commit();
    let address = available_address();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let created = add_source(&address, repository.root().to_str().unwrap()).await;
    assert_eq!(created.0, 201);
    assert_eq!(created.1["mappingCount"], 0);
    timeout(Duration::from_secs(30), async {
        loop {
            let source = sources(&address).await[0].clone();
            if source["revision"] == revision.as_str() {
                assert_eq!(source["mappingCount"], 1);
                return;
            }
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the background check finds the commit");
    let path = format!(
        "/api/v1/mappings/sources/{}",
        created.1["id"].as_str().unwrap()
    );
    let check = format!("{path}/check");
    assert_eq!(request(&address, "POST", &check, None).await.0, 202);
    assert_eq!(request(&address, "DELETE", &path, None).await.0, 204);
    assert_eq!(request(&address, "POST", &check, None).await.0, 404);
    stop_host(child).await;
}

async fn add_source(address: &str, repository: &str) -> (u16, Value) {
    let source = json!({
        "displayName": "Fixture repository",
        "repository": repository,
        "branch": "main",
    });
    request(address, "POST", "/api/v1/mappings/sources", Some(source)).await
}

async fn sources(address: &str) -> Value {
    let (status, sources) = request(address, "GET", "/api/v1/mappings/sources", None).await;
    assert_eq!(status, 200);
    sources
}

async fn stop_host(child: tokio::process::Child) {
    let process_id = child.id().expect("running host has a process ID");
    let signal = std::process::Command::new("kill")
        .args(["-TERM", &process_id.to_string()])
        .status()
        .expect("SIGTERM command runs");
    assert!(signal.success());
    let output = timeout(Duration::from_secs(30), child.wait_with_output())
        .await
        .expect("host stops before the deadline")
        .expect("host process can be reaped");
    assert!(output.status.success());
}

fn available_address() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("test port is reserved");
    listener
        .local_addr()
        .expect("test listener has an address")
        .to_string()
}

async fn wait_until_listening(address: &str) {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(1))
        .build()
        .unwrap();
    timeout(Duration::from_secs(60), async {
        loop {
            if client
                .get(format!("http://{address}/"))
                .send()
                .await
                .is_ok()
            {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("host listens before the deadline");
}

async fn request(address: &str, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let response = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .request(method.parse().unwrap(), format!("http://{address}{path}"))
        .header("content-type", "application/json")
        .body(body.map_or_else(String::new, |body| body.to_string()))
        .send()
        .await
        .unwrap();
    let status = response.status().as_u16();
    let payload = response.bytes().await.unwrap();
    let body = if payload.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&payload).unwrap_or_else(|_| {
            Value::String(String::from_utf8(payload.to_vec()).expect("HTTP document is UTF-8"))
        })
    };
    (status, body)
}
