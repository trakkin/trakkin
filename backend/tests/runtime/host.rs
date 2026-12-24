use std::{process::Stdio, time::Duration};

use reqwest::{RequestBuilder, Response, StatusCode};
use serde_json::{Value, json};
use tempfile::tempdir;
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

use trakkin_fixtures::git::GitServer;

use crate::support::{database::prepared_directory, isolated};

mod administration;
mod authentication;

const ADMIN_PASSWORD: &str = "test-only password";

#[derive(Clone)]
struct TestHost {
    address: String,
    cookie: tokio::sync::OnceCell<String>,
}

impl std::ops::Deref for TestHost {
    type Target = str;
    fn deref(&self) -> &str {
        &self.address
    }
}

impl std::fmt::Display for TestHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.address.fmt(f)
    }
}

impl TestHost {
    async fn admin(&self) -> &str {
        self.cookie
            .get_or_init(|| async {
                let response = reqwest::Client::new()
                    .post(format!("http://{self}/api/v1/auth/login"))
                    .json(&json!({"username":"admin", "password": ADMIN_PASSWORD}))
                    .send()
                    .await
                    .unwrap();
                assert_eq!(response.status(), 204);
                cookie(&response)
            })
            .await
    }
}

fn host_command(directory: &std::path::Path, address: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_trakkin"));
    command
        .env("TRAKKIN_APP_BIND", address)
        .env("TRAKKIN_APP_UPDATE_CHECKS_ENABLED", "false")
        .env_remove("TRAKKIN_APP_AUTH_ENABLED")
        .env("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD", ADMIN_PASSWORD)
        .env("TRAKKIN_APP_INITIAL_ADMIN_USERNAME", "admin")
        .env("TRAKKIN_APP_PUBLIC_URL", format!("http://{address}"))
        .env_remove("TRAKKIN_APP_INITIAL_ADMIN_OIDC_SUBJECT")
        .env_remove("TRAKKIN_APP_OIDC_CLIENT_ID")
        .env_remove("TRAKKIN_APP_OIDC_CLIENT_SECRET")
        .env_remove("TRAKKIN_APP_OIDC_ISSUER")
        .env("TRAKKIN_APP_DATA_DIR", directory)
        .env(
            "TRAKKIN_APP_PROVIDER_RUNTIME_DIR",
            directory.join("provider-runtime"),
        )
        .env_remove("TRAKKIN_APP_DATABASE_URL")
        .env_remove("TRAKKIN_APP_MASTER_KEY")
        // A new installation downloads the official mappings, which is slow and needs the network.
        .env("https_proxy", "http://127.0.0.1:1")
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

fn cookie(response: &Response) -> String {
    let header = response.headers()["set-cookie"].to_str().unwrap();
    assert!(header.contains("HttpOnly") && header.contains("SameSite=Lax"));
    header.split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn invalid_invocations_never_initialize_storage() {
    let directory = tempdir().unwrap();
    let address = available_address();
    for args in [
        ["unknown", ""],
        ["restore", "extra"],
        ["healthcheck", "extra"],
    ] {
        let status = timeout(
            Duration::from_secs(5),
            host_command(directory.path(), &address).args(args).status(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(!status.success());
    }
    for name in ["TRAKKIN_APP_DATABASE_URL", "TRAKKIN_APP_MASTER_KEY"] {
        let status = host_command(directory.path(), &address)
            .env(name, " ")
            .status()
            .await
            .unwrap();
        assert!(!status.success());
    }
    let status = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_AUTH_ENABLED", "off")
        .status()
        .await
        .unwrap();
    assert!(!status.success());
    assert_eq!(directory.path().read_dir().unwrap().count(), 0);
}

#[tokio::test]
async fn automatic_quarantine_rejects_database_and_key_overrides() {
    let directory = tempdir().unwrap();
    let marker = directory
        .path()
        .join(trakkin::runtime::backup::RESTORE_MARKER);
    std::fs::write(&marker, "restore required").unwrap();
    for (name, value) in [
        (
            "TRAKKIN_APP_DATABASE_URL",
            "postgresql://127.0.0.1:1/other".to_owned(),
        ),
        ("TRAKKIN_APP_MASTER_KEY", "aa".repeat(32)),
    ] {
        let result = host_command(directory.path(), &available_address())
            .env(name, value)
            .stderr(Stdio::piped())
            .output()
            .await
            .unwrap();
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("managed PostgreSQL"));
        assert!(marker.exists());
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_key_rotation_fences_startup_backup_and_live_instances() {
    let directory = prepared_directory().await;
    let address = available_address();
    let host = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let original = std::fs::read(directory.path().join("master.key")).unwrap();
    let live = host_command(directory.path(), &address)
        .arg("rotate-master-key")
        .stderr(Stdio::piped())
        .output()
        .await
        .unwrap();
    assert!(!live.status.success());
    assert!(String::from_utf8_lossy(&live.stderr).contains("data directory is in use"));
    assert_eq!(
        std::fs::read(directory.path().join("master.key")).unwrap(),
        original
    );
    assert!(
        !directory
            .path()
            .join(trakkin::runtime::key_rotation::PENDING_KEY)
            .exists()
    );
    stop_host(host).await;
    std::fs::write(
        directory
            .path()
            .join(trakkin::runtime::key_rotation::PENDING_KEY),
        [42; 32],
    )
    .unwrap();
    let startup = host_command(directory.path(), &address)
        .stderr(Stdio::piped())
        .output()
        .await
        .unwrap();
    assert!(!startup.status.success());
    assert!(String::from_utf8_lossy(&startup.stderr).contains("rotation is pending"));
    let archive_directory = tempdir().unwrap();
    let archive = archive_directory.path().join("blocked.tar");
    let backup = host_command(directory.path(), &address)
        .arg("backup")
        .arg(&archive)
        .stderr(Stdio::piped())
        .output()
        .await
        .unwrap();
    assert!(!backup.status.success());
    assert!(String::from_utf8_lossy(&backup.stderr).contains("pending master-key rotation"));
    assert!(!archive.exists());
    for variable in ["TRAKKIN_APP_DATABASE_URL", "TRAKKIN_APP_MASTER_KEY"] {
        let unsupported = host_command(directory.path(), &address)
            .arg("rotate-master-key")
            .env(variable, "override")
            .stderr(Stdio::piped())
            .output()
            .await
            .unwrap();
        assert!(!unsupported.status.success());
        assert!(
            String::from_utf8_lossy(&unsupported.stderr)
                .contains("without database/master-key overrides")
        );
    }
    let rotation = host_command(directory.path(), &address)
        .arg("rotate-master-key")
        .stderr(Stdio::piped())
        .output()
        .await
        .unwrap();
    assert!(
        rotation.status.success(),
        "{}",
        String::from_utf8_lossy(&rotation.stderr)
    );
    assert_eq!(
        std::fs::read(directory.path().join("master.key")).unwrap(),
        [42; 32]
    );
    assert!(
        !directory
            .path()
            .join(trakkin::runtime::key_rotation::PENDING_KEY)
            .exists()
    );
    let host = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    stop_host(host).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn external_host_starts_with_user_controlled_provider_registry_and_stops_cleanly() {
    let directory = tempdir().unwrap();
    let address = available_address();
    let child = host_command(directory.path(), &address)
        .spawn()
        .expect("fresh host process starts");
    wait_until_listening(&address).await;
    assert_eq!(
        request(&address, "GET", "/readyz", None).await,
        (200, json!({"ready": true}))
    );
    let client = reqwest::Client::new();
    let cross_origin = client
        .post(format!("http://{address}/api/v1/mappings/check"))
        .header("origin", "https://unrelated.example")
        .json(&json!({"text": "fixture://a <=> fixture://b"}))
        .send()
        .await
        .unwrap();
    assert_eq!(cross_origin.status(), 403);
    let same_origin = client
        .post(format!("http://{address}/api/v1/mappings/check"))
        .header("cookie", address.admin().await)
        .header("origin", format!("http://{address}"))
        .json(&json!({"text": "fixture://a <=> fixture://b"}))
        .send()
        .await
        .unwrap();
    assert_eq!(same_origin.status(), 200);
    let official = request(&address, "GET", "/api/v1/provider-sources", None).await;
    assert_eq!(official.0, 200);
    let source = official
        .1
        .as_array()
        .unwrap()
        .iter()
        .find(|source| source["repositoryUrl"] == "https://ghcr.io/trakkin/trakkin-providers")
        .expect("official provider source");
    assert_eq!(
        source["publisher"],
        json!({
            "method": "keyless",
            "issuer": "https://token.actions.githubusercontent.com",
            "identities": ["https://github.com/trakkin/trakkin-providers/.github/workflows/publish.yaml@refs/heads/main"]
        })
    );
    assert_eq!(
        request(&address, "GET", "/api/v1/providers", None).await,
        (200, json!([]))
    );
    let mappings = request(&address, "GET", "/api/v1/mappings/state", None).await;
    assert_eq!(mappings.0, 200);
    assert_eq!(mappings.1["records"], "0");
    assert_eq!(mappings.1["active"], "0");
    let page = request(&address, "GET", "/api/v1/mappings", None).await;
    assert_eq!(page.0, 200);
    assert_eq!(page.1["items"], json!([]));
    assert_eq!(page.1["fingerprint"], mappings.1["fingerprint"]);
    let mutation = request(&address, "POST", "/api/v1/mappings", None).await;
    assert_eq!(mutation.0, 400);
    assert_eq!(mutation.1["message"], "mapping request body is invalid");
    let record = "example.identities://title/tt0133093 <=> example.registry://movie/603";
    let check = request(
        &address,
        "POST",
        "/api/v1/mappings/check",
        Some(json!({"text": record})),
    )
    .await;
    assert_eq!(check.0, 200);
    assert_eq!(check.1["diagnostics"], json!([]));
    assert_eq!(check.1["form"]["operator"], "<=>");
    let saved = request(
        &address,
        "POST",
        "/api/v1/mappings",
        Some(json!({"expectedFingerprint": mappings.1["fingerprint"], "record": record})),
    )
    .await;
    assert_eq!(saved.0, 200);
    assert_eq!(saved.1["records"], "1");
    assert_eq!(saved.1["active"], "1");
    let page = request(&address, "GET", "/api/v1/mappings", None).await;
    assert_eq!(page.0, 200);
    assert_eq!(page.1["fingerprint"], saved.1["fingerprint"]);
    assert_eq!(page.1["items"][0]["canonicalStatement"], record);
    let stale = request(
        &address,
        "POST",
        "/api/v1/mappings",
        Some(json!({"expectedFingerprint": mappings.1["fingerprint"], "record": record})),
    )
    .await;
    assert_eq!(stale.0, 409);
    assert_eq!(stale.1["code"], "mappings_changed");
    assert_eq!(
        request(
            &address,
            "GET",
            "/api/v1/mappings/sources/local/export",
            None
        )
        .await,
        (200, Value::String(format!("{record}\n")))
    );
    let source_status = request(&address, "GET", "/api/v1/mappings/sources", None).await;
    assert_eq!(
        mapping_source(&source_status.1, "local")["cachedRecords"],
        "1"
    );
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
async fn independent_instances_keep_private_mappings_and_keys_separate_across_restart() {
    use std::os::unix::fs::PermissionsExt;

    let first_directory = prepared_directory().await;
    let second_directory = prepared_directory().await;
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

    let first_record = "example.identities://title/tt0133093 <=> example.registry://movie/603";
    let second_record = "example.identities://title/tt0133093 <=> example.registry://movie/604";
    for (address, record) in [
        (&first_address, first_record),
        (&second_address, second_record),
    ] {
        let state = request(address, "GET", "/api/v1/mappings/state", None).await;
        assert_eq!(state.0, 200);
        assert_eq!(state.1["records"], "0");
        let saved = request(
            address,
            "POST",
            "/api/v1/mappings",
            Some(json!({"expectedFingerprint": state.1["fingerprint"], "record": record})),
        )
        .await;
        assert_eq!(saved.0, 200);
        assert_eq!(saved.1["records"], "1");
    }

    let first_page = request(&first_address, "GET", "/api/v1/mappings", None).await;
    let second_page = request(&second_address, "GET", "/api/v1/mappings", None).await;
    assert_eq!(first_page.0, 200);
    assert_eq!(second_page.0, 200);
    assert_eq!(first_page.1["items"].as_array().unwrap().len(), 1);
    assert_eq!(second_page.1["items"].as_array().unwrap().len(), 1);
    assert_eq!(first_page.1["items"][0]["canonicalStatement"], first_record);
    assert_eq!(
        second_page.1["items"][0]["canonicalStatement"],
        second_record
    );
    assert_ne!(first_page.1["fingerprint"], second_page.1["fingerprint"]);

    let client = reqwest::Client::new();
    for (receiver, origin) in [
        (&first_address, &second_address),
        (&second_address, &first_address),
    ] {
        let rejected = client
            .post(format!("http://{receiver}/api/v1/mappings/check"))
            .header("origin", format!("http://{origin}"))
            .json(&json!({"text": first_record}))
            .send()
            .await
            .unwrap();
        assert_eq!(rejected.status(), 403);
        assert_eq!(
            rejected.json::<Value>().await.unwrap()["code"],
            "invalid_origin"
        );
    }

    stop_host(first).await;
    assert_eq!(
        request(&second_address, "GET", "/api/v1/mappings", None).await,
        second_page
    );
    let restarted = host_command(first_directory.path(), &first_address)
        .spawn()
        .unwrap();
    wait_until_listening(&first_address).await;
    assert_eq!(
        request(&first_address, "GET", "/api/v1/mappings", None).await,
        first_page
    );
    assert_eq!(
        std::fs::read(first_directory.path().join("master.key")).unwrap(),
        first_key
    );
    stop_host(second).await;
    assert_eq!(
        request(&first_address, "GET", "/api/v1/mappings", None).await,
        first_page
    );
    stop_host(restarted).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn external_database_survives_host_process_kill_and_recovery() {
    use sqlx::ConnectOptions;
    use trakkin::storage::database::DatabaseRuntime;

    let database_directory = prepared_directory().await;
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

    let state = request(&address, "GET", "/api/v1/mappings/state", None).await;
    assert_eq!(state.0, 200);
    let saved = request(
        &address,
        "POST",
        "/api/v1/mappings",
        Some(json!({
            "expectedFingerprint": state.1["fingerprint"],
            "record": "example.identities://title/tt0133093 <=> example.registry://movie/603"
        })),
    )
    .await;
    assert_eq!(saved.0, 200);
    let page = request(&address, "GET", "/api/v1/mappings", None).await;
    assert_eq!(page.0, 200);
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
    assert_eq!(
        request(&address, "GET", "/api/v1/mappings", None).await,
        page
    );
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
async fn restore_command_preserves_private_overlays_without_serving() {
    let directory = prepared_directory().await;
    let address = available_address();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let original_address = address.clone();
    let state = request(&original_address, "GET", "/api/v1/mappings/state", None).await;
    let saved = request(
        &original_address,
        "POST",
        "/api/v1/mappings",
        Some(json!({
            "expectedFingerprint": state.1["fingerprint"],
            "record": "example.identities://title/tt0133093 <=> example.registry://movie/603"
        })),
    )
    .await;
    assert_eq!(saved.0, 200);
    stop_host(child).await;
    let reserved = std::net::TcpListener::bind(&*address).unwrap();
    let status = timeout(
        Duration::from_secs(60),
        host_command(directory.path(), &address)
            .arg("restore")
            .status(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(status.success());
    drop(reserved);
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let mappings = request(&address, "GET", "/api/v1/mappings", None).await;
    assert_eq!(mappings.0, 200);
    assert_eq!(
        mappings.1["items"][0]["canonicalStatement"],
        "example.identities://title/tt0133093 <=> example.registry://movie/603"
    );
    stop_host(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_backup_restores_instance_data_at_a_new_location() {
    let directory = prepared_directory().await;
    let output = tempdir().unwrap();
    let address = available_address();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let original = address.clone();
    let state = request(&original, "GET", "/api/v1/mappings/state", None).await;
    let saved = request(
        &original,
        "POST",
        "/api/v1/mappings",
        Some(json!({
            "expectedFingerprint": state.1["fingerprint"],
            "record": "example.identities://title/tt0133093 <=> example.registry://movie/603"
        })),
    )
    .await;
    assert_eq!(saved.0, 200);
    let publisher = json!({
        "method": "keyless",
        "issuer": "https://token.actions.githubusercontent.com",
        "identities": ["https://github.com/example/library/.github/workflows/build.yaml@refs/heads/main"]
    });
    let listed = request(
        &original,
        "POST",
        "/api/v1/provider-sources",
        Some(json!({"repositoryUrl": "http://127.0.0.1:9/backup-fixture", "publisher": publisher})),
    )
    .await;
    assert_eq!(listed.0, 201);
    assert_eq!(listed.1["publisher"], publisher);
    assert!(listed.1["revokedAt"].is_string());
    let trust_path = format!(
        "/api/v1/provider-sources/{}/trust",
        listed.1["id"].as_str().unwrap()
    );
    let trusted = request(
        &original,
        "PUT",
        &trust_path,
        Some(json!({"trusted": true})),
    )
    .await;
    assert_eq!(trusted.0, 200);
    assert!(trusted.1["revokedAt"].is_null());
    let revoked = request(
        &original,
        "PUT",
        &trust_path,
        Some(json!({"trusted": false})),
    )
    .await;
    assert_eq!(revoked.0, 200);
    assert!(revoked.1["revokedAt"].is_string());
    let archive = output.path().join("private-backup.tar");
    assert!(
        !host_command(directory.path(), &address)
            .arg("backup")
            .arg(&archive)
            .status()
            .await
            .unwrap()
            .success()
    );
    assert!(!archive.exists());
    stop_host(child).await;
    assert!(
        host_command(directory.path(), &address)
            .arg("backup")
            .arg(&archive)
            .status()
            .await
            .unwrap()
            .success()
    );
    let restored_directory = output.path().join("restored");
    assert!(
        host_command(directory.path(), &address)
            .arg("restore-backup")
            .arg(&archive)
            .arg(&restored_directory)
            .status()
            .await
            .unwrap()
            .success()
    );
    assert!(
        restored_directory
            .join(trakkin::runtime::backup::RESTORE_MARKER)
            .exists()
    );
    let restored_address = available_address();
    let child = host_command(&restored_directory, &restored_address)
        .spawn()
        .unwrap();
    wait_until_listening(&restored_address).await;
    let mappings = request(&restored_address, "GET", "/api/v1/mappings", None).await;
    assert_eq!(mappings.0, 200);
    assert_eq!(
        mappings.1["items"][0]["canonicalStatement"],
        "example.identities://title/tt0133093 <=> example.registry://movie/603"
    );
    let sources = request(&restored_address, "GET", "/api/v1/provider-sources", None).await;
    assert_eq!(sources.0, 200);
    assert_eq!(sources.1.as_array().unwrap().len(), 2);
    let retained = sources
        .1
        .as_array()
        .unwrap()
        .iter()
        .find(|source| source["id"] == trusted.1["id"])
        .unwrap();
    assert_eq!(retained["id"], trusted.1["id"]);
    assert_eq!(retained["publisher"], publisher);
    assert_eq!(retained["revokedAt"], revoked.1["revokedAt"]);
    assert_eq!(
        retained["lastError"],
        "Refresh this provider source after restoring a backup."
    );
    let refreshed = request(
        &restored_address,
        "POST",
        &format!(
            "/api/v1/provider-sources/{}/refresh",
            trusted.1["id"].as_str().unwrap()
        ),
        None,
    )
    .await;
    assert_eq!(refreshed.0, 409);
    assert_eq!(refreshed.1["code"], "provider_conflict");
    let trusted_again = request(
        &restored_address,
        "PUT",
        &trust_path,
        Some(json!({"trusted": true})),
    )
    .await;
    assert_eq!(trusted_again.0, 200);
    assert!(trusted_again.1["revokedAt"].is_null());
    assert!(
        !restored_directory
            .join(trakkin::runtime::backup::RESTORE_MARKER)
            .exists()
    );
    stop_host(child).await;
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    assert_eq!(
        request(&original, "GET", "/api/v1/mappings", None).await.0,
        200
    );
    stop_host(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn native_http_actions_have_local_request_ids_and_downloadable_private_value_free_logs() {
    let directory = prepared_directory().await;
    let address = available_address();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let response = reqwest::Client::new()
        .post(format!(
            "http://{address}/api/v1/mappings/check?token=private-query"
        ))
        .json(&json!({"text": "fixture://private-record <=> fixture://another-private-record"}))
        .header(
            "cookie",
            format!("synthetic-private-cookie; {}", address.admin().await),
        )
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let request_id = response.headers()["x-request-id"]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(uuid::Uuid::parse_str(&request_id).is_ok());
    assert_eq!(
        response.json::<Value>().await.unwrap()["diagnostics"],
        json!([])
    );
    stop_host(child).await;
    let logs = std::fs::read_to_string(directory.path().join("logs/trakkin.jsonl")).unwrap();
    let records: Vec<Value> = logs
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let started = records
        .iter()
        .find(|record| {
            record["fields"]["event.name"] == "http.request.started"
                && record["span"]["request.id"] == request_id
        })
        .unwrap_or_else(|| panic!("correlated user action was not retained: {logs}"));
    assert_eq!(started["span"]["http.route"], "/api/v1/mappings/check");
    for private in [
        "synthetic-private-cookie",
        "private-query",
        "private-record",
    ] {
        assert!(!logs.contains(private));
    }
    let restarted = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let download = reqwest::Client::new()
        .get(format!("http://{address}/api/v1/logs/download"))
        .header("cookie", address.admin().await)
        .send()
        .await
        .unwrap();
    assert_eq!(download.status(), 200);
    let exported = download.text().await.unwrap();
    assert!(exported.contains(&request_id));
    for private in [
        "synthetic-private-cookie",
        "private-query",
        "private-record",
    ] {
        assert!(!exported.contains(private));
    }
    let (code, operations) = request(&address, "GET", "/api/v1/operations", None).await;
    assert_eq!(code, 200);
    assert_eq!(operations["libraries"], json!([]));
    assert!(operations["mappingRevision"].is_string());
    stop_host(restarted).await;
}

fn mapping_source<'a>(page: &'a Value, id: &str) -> &'a Value {
    page["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|source| source["id"] == id)
        .expect("mapping source")
}

#[tokio::test(flavor = "multi_thread")]
async fn user_managed_git_sources_fetch_without_a_browser_and_control_activation() {
    let directory = prepared_directory().await;
    let remote_directory = tempdir().unwrap();
    let server = GitServer::open(remote_directory.path()).await;
    let record = "example.identities://title/tt0133093 <=> example.registry://movie/603";
    let revision = server.commit(record).await;
    let address = available_address();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let initial = request(&address, "GET", "/api/v1/mappings/state", None).await;
    let sources = request(&address, "GET", "/api/v1/mappings/sources", None).await;
    assert_eq!(sources.1["fingerprint"], initial.1["fingerprint"]);
    let settings = |fingerprint: &Value, enabled: bool| {
        json!({
            "expectedFingerprint": fingerprint,
            "displayName": "Fixture repository",
            "url": server.remote,
            "branch": "main",
            "intervalMinutes": 1,
            "enabled": enabled,
        })
    };
    let created = request(
        &address,
        "POST",
        "/api/v1/mappings/sources",
        Some(settings(&initial.1["fingerprint"], true)),
    )
    .await;
    assert_eq!(created.0, 200);
    let (source, fingerprint) = timeout(Duration::from_secs(30), async {
        loop {
            let (code, page) = request(&address, "GET", "/api/v1/mappings/sources", None).await;
            assert_eq!(code, 200);
            if let Some(source) = page["sources"]
                .as_array()
                .unwrap()
                .iter()
                .find(|source| source["url"] == server.remote && source["revision"] == revision)
            {
                break (source.clone(), page["fingerprint"].clone());
            }
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the background import publishes the commit");
    let page = request(&address, "GET", "/api/v1/mappings", None).await;
    assert_eq!(page.1["items"][0]["canonicalStatement"], record);
    assert_eq!(source["displayName"], "Fixture repository");
    assert_eq!(source["branch"], "main");
    assert_eq!(source["consecutiveFailures"], 0);
    let check_time = |field: &str| {
        time::OffsetDateTime::parse(
            source[field].as_str().unwrap(),
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap()
    };
    assert!(check_time("lastCheckedAt") < check_time("nextCheckAt"));
    let source_id = source["id"].as_str().unwrap();
    let source_path = format!("/api/v1/mappings/sources/{source_id}");
    let disabled = request(
        &address,
        "PUT",
        &source_path,
        Some(settings(&fingerprint, false)),
    )
    .await;
    assert_eq!(disabled.0, 200);
    assert_eq!(disabled.1["records"], "0");
    let sources = request(&address, "GET", "/api/v1/mappings/sources", None).await;
    let cached = mapping_source(&sources.1, source_id);
    assert_eq!(cached["cachedRecords"], "1");
    assert_eq!(cached["revision"], revision);
    let disabled_refresh = request(
        &address,
        "POST",
        &format!("{source_path}/refresh"),
        Some(json!({"expectedFingerprint":disabled.1["fingerprint"]})),
    )
    .await;
    assert_eq!(disabled_refresh.0, 400);
    let saved = request(
        &address,
        "POST",
        "/api/v1/mappings",
        Some(json!({"expectedFingerprint":disabled.1["fingerprint"], "record":record})),
    )
    .await;
    assert_eq!(saved.0, 200);
    assert_eq!(saved.1["records"], "1");
    let sources = request(&address, "GET", "/api/v1/mappings/sources", None).await;
    let local = mapping_source(&sources.1, "local");
    assert_eq!(local["cachedRecords"], "1");
    assert!(local["revision"].is_string());
    let local_refresh = request(
        &address,
        "POST",
        "/api/v1/mappings/sources/local/refresh",
        Some(json!({"expectedFingerprint":saved.1["fingerprint"]})),
    )
    .await;
    assert_eq!(local_refresh.0, 400);
    let removed = request(
        &address,
        "DELETE",
        &source_path,
        Some(json!({"expectedFingerprint":saved.1["fingerprint"]})),
    )
    .await;
    assert_eq!(removed.0, 200);
    assert_eq!(removed.1["records"], "1");
    stop_host(child).await;
}

async fn unconfigured_host(
    directory: &std::path::Path,
    address: &str,
) -> (tokio::process::Child, String) {
    setup_host(directory, address, false, None).await
}

async fn setup_host(
    directory: &std::path::Path,
    address: &str,
    enforce: bool,
    prefix: Option<&str>,
) -> (tokio::process::Child, String) {
    let console = tempfile::NamedTempFile::new().unwrap();
    let mut command = host_command(directory, address);
    if enforce {
        command.env("TRAKKIN_APP_AUTH_ENABLED", "true");
    }
    if let Some(prefix) = prefix {
        command.env(
            "TRAKKIN_APP_PUBLIC_URL",
            format!("http://{address}{prefix}"),
        );
    } else {
        command.env_remove("TRAKKIN_APP_PUBLIC_URL");
    }
    let child = command
        .env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD")
        .env_remove("TRAKKIN_APP_INITIAL_ADMIN_USERNAME")
        .stderr(console.reopen().unwrap())
        .spawn()
        .unwrap();
    wait_until_listening(address).await;
    let output = std::fs::read_to_string(console.path()).unwrap();
    let code = output
        .lines()
        .find_map(|line| line.strip_prefix("Trakkin setup code: "))
        .unwrap()
        .to_owned();
    assert!(
        !std::fs::read_to_string(directory.join("logs/trakkin.jsonl"))
            .unwrap()
            .contains(&code)
    );
    (child, code)
}

#[cfg(feature = "bundled")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires the bundled frontend, Node.js and Playwright Chromium"]
async fn live_browser_uses_an_isolated_host() {
    for prefix in ["", "/preview/reader"] {
        live_browser(prefix).await;
    }
}

#[cfg(feature = "bundled")]
async fn live_browser(prefix: &str) {
    let directory = prepared_directory().await;
    let database = isolated::start(directory.path()).await.unwrap();
    sqlx::query(
        "INSERT INTO provider_sources (id, repository_url, trusted_at, last_checked_at)
VALUES (
    gen_random_uuid(), 'https://registry.example/providers',
    current_timestamp, current_timestamp
)",
    )
    .execute(&database.pool())
    .await
    .unwrap();
    database.shutdown().await.unwrap();

    let address = available_address();
    let (host, code) = setup_host(
        directory.path(),
        &address,
        false,
        (!prefix.is_empty()).then_some(prefix),
    )
    .await;
    let result = timeout(
        Duration::from_secs(90),
        Command::new("node")
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../frontend"))
            .env("TRAKKIN_TEST_SETUP_CODE", code)
            .args(["--import", "tsx", "tests/live.ts"])
            .arg(format!("http://{address}{prefix}/"))
            .kill_on_drop(true)
            .status(),
    )
    .await;
    stop_host(host).await;
    assert!(result.unwrap().unwrap().success());
}

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_retires_runtime_with_an_open_log_stream() {
    let directory = prepared_directory().await;
    let address = available_address();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let stream = timeout(
        Duration::from_secs(5),
        reqwest::Client::new()
            .get(format!("http://{address}/api/v1/logs/stream"))
            .header("cookie", address.admin().await)
            .send(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(stream.status(), 200);

    stop_host(child).await;
    drop(stream);

    let logs = std::fs::read_to_string(directory.path().join("logs/trakkin.jsonl")).unwrap();
    assert!(logs.contains("HTTP drain deadline exceeded"));
    assert!(logs.contains("host runtime stopped"));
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

fn available_address() -> TestHost {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("test port is reserved");
    let address = listener
        .local_addr()
        .expect("test listener has an address")
        .to_string();
    TestHost {
        address,
        cookie: tokio::sync::OnceCell::new(),
    }
}

async fn wait_until_listening(address: &str) {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(1))
        .build()
        .unwrap();
    timeout(Duration::from_secs(60), async {
        loop {
            if client
                .get(format!("http://{address}/readyz"))
                .send()
                .await
                .is_ok_and(|response| response.status().is_success())
            {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("host listens before the deadline");
}

async fn request(
    address: &TestHost,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> (u16, Value) {
    let response = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
        .request(method.parse().unwrap(), format!("http://{address}{path}"))
        .header("content-type", "application/json")
        .header("cookie", address.admin().await)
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

#[tokio::test(flavor = "multi_thread")]
async fn encrypted_online_backups_verify_restore_and_prune_only_our_archives() {
    use age::secrecy::ExposeSecret;

    let directory = prepared_directory().await;
    let output = tempdir().unwrap();
    let address = available_address();
    let key = age::pq::Identity::generate();
    let keyfile = output.path().join("identity");
    std::fs::write(&keyfile, key.to_string().expose_secret()).unwrap();
    let host = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_BACKUP_DESTINATION", output.path())
        .env("TRAKKIN_APP_BACKUP_RECIPIENT", key.to_public().to_string())
        .env("TRAKKIN_APP_BACKUP_RETENTION_COUNT", "1")
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    let path = "/api/v1/admin/backups";
    let overview = "/api/v1/admin/overview";
    let settings = "/api/v1/settings/instance";
    let schedule = json!({"options":[
        {"variable":"TRAKKIN_APP_BACKUP_SCHEDULE","value":"0 0 1 1 *"},
        {"variable":"TRAKKIN_APP_BACKUP_ENABLED","value":"true"}
    ]});
    assert_eq!(
        request(&address, "PUT", settings, Some(schedule)).await.0,
        200
    );
    assert!(request(&address, "GET", overview, None).await.1["nextBackup"].is_number());
    let mut archives = Vec::new();
    for _ in 0..2 {
        assert_eq!(request(&address, "POST", path, None).await.0, 202);
        let latest = tokio::time::timeout(std::time::Duration::from_secs(90), async {
            loop {
                let (_, runs) = request(&address, "GET", path, None).await;
                if runs[0]["finishedAt"].is_number() {
                    break runs[0].clone();
                }
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            }
        })
        .await
        .unwrap();
        assert!(latest["error"].is_null(), "{latest}");
        assert_eq!(latest["encrypted"], true);
        let archive = output.path().join(format!(
            "trakkin-{}.tar.age",
            latest["id"].as_str().unwrap()
        ));
        assert_eq!(
            std::fs::metadata(&archive).unwrap().len(),
            latest["sizeBytes"].as_u64().unwrap()
        );
        archives.push(archive);
    }
    assert!(!archives[0].exists());
    assert!(keyfile.exists());
    let restored = output.path().join("restored");
    let result = host_command(directory.path(), &address)
        .arg("restore-backup")
        .arg(&archives[1])
        .arg(&restored)
        .env("TRAKKIN_APP_BACKUP_IDENTITY", &keyfile)
        .stderr(std::process::Stdio::piped())
        .output()
        .await
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    stop_host(host).await;
    let next = available_address();
    let host = host_command(&restored, &next).spawn().unwrap();
    wait_until_listening(&next).await;
    assert_eq!(request(&next, "GET", "/api/v1/users", None).await.0, 200);
    assert_eq!(request(&next, "GET", path, None).await.1, json!([]));
    assert!(request(&next, "GET", overview, None).await.1["nextBackup"].is_null());
    stop_host(host).await;
}
