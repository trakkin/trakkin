mod administration;
mod authentication;

use std::{
    fs::{self, File},
    net::TcpListener,
    path::Path,
    process::{Output, Stdio},
    time::Duration,
};

use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, redirect::Policy};
use serde_json::{Value, json};
use tempfile::tempdir;
use tokio::{
    process::{Child, Command},
    sync::OnceCell,
    time::{sleep, timeout},
};
use trakkin::runtime::key_rotation::PENDING_KEY;
use trakkin_fixtures::git::GitServer;
use uuid::Uuid;

use crate::support::database::{TestDatabase, prepared_directory};

const ADMIN_PASSWORD: &str = "test-only password";
const RECORD: &str = "example.identities://title/tt0133093 <=> example.registry://movie/603";

/// The address of a host and the session of its administrator.
struct TestHost {
    address: String,
    cookie: OnceCell<String>,
}

impl TestHost {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        Self {
            address: listener.local_addr().unwrap().to_string(),
            cookie: OnceCell::new(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.address)
    }

    async fn admin(&self) -> &str {
        let login = async || {
            let response = Client::new()
                .post(self.url("/api/v1/auth/login"))
                .json(&json!({ "username": "admin", "password": ADMIN_PASSWORD }))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), 204);
            cookie(&response)
        };
        self.cookie.get_or_init(login).await
    }

    /// A command that manages its own database.
    fn command(&self, directory: &Path) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_trakkin"));
        command
            .env("TRAKKIN_APP_BIND", &self.address)
            .env("TRAKKIN_APP_UPDATE_CHECKS_ENABLED", "false")
            .env_remove("TRAKKIN_APP_AUTH_ENABLED")
            .env("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD", ADMIN_PASSWORD)
            .env("TRAKKIN_APP_INITIAL_ADMIN_USERNAME", "admin")
            .env("TRAKKIN_APP_PUBLIC_URL", self.url(""))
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
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        command
    }

    /// A command that uses an existing database.
    fn command_on(&self, database: &TestDatabase) -> Command {
        let mut command = self.command(database.path());
        command.env("TRAKKIN_APP_DATABASE_URL", database.url());
        command
    }

    async fn start(&self, command: &mut Command) -> Child {
        let mut child = command.spawn().unwrap();
        let client = Client::builder().timeout(Duration::from_secs(1));
        let client = client.build().unwrap();
        let started = async {
            loop {
                let ready = client.get(self.url("/readyz")).send().await;
                if ready.is_ok_and(|response| response.status().is_success()) {
                    return;
                }
                sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            started = timeout(Duration::from_secs(60), started) => started.unwrap(),
            status = child.wait() => panic!("the host stopped while starting: {status:?}"),
        }
        child
    }

    async fn request(&self, method: Method, path: &str, body: Option<Value>) -> (u16, Value) {
        let client = Client::builder().redirect(Policy::none());
        let response = client
            .build()
            .unwrap()
            .request(method, self.url(path))
            .header("content-type", "application/json")
            .header("cookie", self.admin().await)
            .body(body.map_or_else(String::new, |body| body.to_string()))
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        let body = response.text().await.unwrap();
        let body = match body.as_str() {
            "" => Value::Null,
            _ => serde_json::from_str(&body).unwrap_or(Value::String(body)),
        };
        (status, body)
    }

    async fn get(&self, path: &str) -> Value {
        let (status, body) = self.request(Method::GET, path, None).await;
        assert_eq!(status, 200, "{path}: {body}");
        body
    }

    async fn save_mapping(&self, record: &str) -> Value {
        let state = self.get("/api/v1/mappings/state").await;
        let command = json!({ "expectedFingerprint": state["fingerprint"], "record": record });
        let saved = self
            .request(Method::POST, "/api/v1/mappings", Some(command))
            .await;
        assert_eq!(saved.0, 200);
        saved.1
    }

    async fn first_mapping(&self) -> Value {
        self.get("/api/v1/mappings").await["items"][0]["canonicalStatement"].take()
    }
}

async fn stop(child: Child) {
    let process = child.id().unwrap().to_string();
    let signal = Command::new("kill").args(["-TERM", &process]).status();
    assert!(signal.await.unwrap().success());
    let output = timeout(Duration::from_secs(30), child.wait_with_output()).await;
    assert!(output.unwrap().unwrap().status.success());
}

/// Runs a command that should exit and returns what it wrote to standard error.
async fn run(command: &mut Command) -> (Output, String) {
    let output = command.stderr(Stdio::piped()).output();
    let output = timeout(Duration::from_secs(60), output).await;
    let output = output.unwrap().unwrap();
    let error = String::from_utf8_lossy(&output.stderr).into_owned();
    (output, error)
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

fn find<'a>(list: &'a Value, field: &str, value: &str) -> &'a Value {
    let mut list = list.as_array().unwrap().iter();
    list.find(|entry| entry[field] == value).unwrap()
}

/// A provider source that can't be reached.
fn provider_source() -> Value {
    json!({
        "repositoryUrl": "http://127.0.0.1:9/fixture",
        "publisher": {
            "method": "keyless",
            "issuer": "https://token.actions.githubusercontent.com",
            "identities": ["https://github.com/example/library/.github/workflows/build.yaml@refs/heads/main"]
        }
    })
}

#[tokio::test]
async fn an_invalid_command_never_creates_files() {
    let directory = tempdir().unwrap();
    let host = TestHost::new();
    let command = || host.command(directory.path());
    for args in [
        ["unknown", ""],
        ["dump", "extra"],
        ["restore", "missing.dump"],
        ["healthcheck", "extra"],
    ] {
        let (output, _) = run(command().args(args)).await;
        assert!(!output.status.success());
    }
    for (name, value) in [
        ("TRAKKIN_APP_DATABASE_URL", " "),
        ("TRAKKIN_APP_MASTER_KEY", " "),
        ("TRAKKIN_APP_AUTH_ENABLED", "off"),
    ] {
        let (output, _) = run(command().env(name, value)).await;
        assert!(!output.status.success());
    }
    for args in [&["dump"][..], &["restore", "trakkin.dump"]] {
        let mut external = command();
        external.env("TRAKKIN_APP_DATABASE_URL", "postgresql://127.0.0.1:1/other");
        let (output, error) = run(external.args(args)).await;
        assert!(!output.status.success());
        assert!(error.contains("use pg_dump and pg_restore"));
    }
    assert_eq!(directory.path().read_dir().unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_master_key_is_only_rotated_offline_and_a_started_rotation_must_finish() {
    let directory = prepared_directory().await;
    let host = TestHost::new();
    let command = || host.command(directory.path());
    let rotate = async || run(command().arg("rotate-master-key")).await;
    let key = directory.path().join("master.key");
    let pending = directory.path().join(PENDING_KEY);
    let child = host.start(&mut command()).await;
    let original = fs::read(&key).unwrap();
    assert_eq!(original.len(), 32);
    let (output, error) = rotate().await;
    assert!(!output.status.success());
    assert!(error.contains("data directory is in use"));
    assert_eq!(fs::read(&key).unwrap(), original);
    assert!(!pending.exists());
    stop(child).await;

    fs::write(&pending, [42; 32]).unwrap();
    let (output, error) = run(&mut command()).await;
    assert!(!output.status.success());
    assert!(error.contains("rotation is pending"));
    for variable in ["TRAKKIN_APP_DATABASE_URL", "TRAKKIN_APP_MASTER_KEY"] {
        let mut overridden = command();
        overridden
            .arg("rotate-master-key")
            .env(variable, "override");
        let (output, error) = run(&mut overridden).await;
        assert!(!output.status.success());
        assert!(error.contains("without database/master-key overrides"));
    }
    let (output, error) = rotate().await;
    assert!(output.status.success(), "{error}");
    assert_eq!(fs::read(&key).unwrap(), [42; 32]);
    assert!(!pending.exists());
    let child = host.start(&mut command()).await;
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_host_on_an_external_database_recovers_after_it_is_killed() {
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let mut child = host.start(&mut host.command_on(&database)).await;
    host.save_mapping(RECORD).await;
    let mappings = host.get("/api/v1/mappings").await;
    let key = database.path().join("master.key");
    let original = fs::read(&key).unwrap();
    child.start_kill().unwrap();
    assert!(!child.wait().await.unwrap().success());

    let child = host.start(&mut host.command_on(&database)).await;
    assert_eq!(host.get("/api/v1/mappings").await, mappings);
    assert_eq!(fs::read(&key).unwrap(), original);
    assert!(!database.path().join("postgres").exists());
    stop(child).await;
    sqlx::query("SELECT 1")
        .execute(&database.pool)
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dump_of_a_running_instance_restores_in_a_new_or_existing_directory() {
    let directory = prepared_directory().await;
    let output = tempdir().unwrap();
    let host = TestHost::new();
    let child = host.start(&mut host.command(directory.path())).await;
    host.save_mapping(RECORD).await;
    let sources = "/api/v1/provider-sources";
    let (status, source) = host
        .request(Method::POST, sources, Some(provider_source()))
        .await;
    assert_eq!(status, 201);
    let publisher = &source["publisher"];
    assert_eq!(publisher, &provider_source()["publisher"]);
    assert!(source["revokedAt"].is_string());
    let source_path = format!("{sources}/{}", source["id"].as_str().unwrap());
    let trust = async |host: &TestHost, trusted| {
        let (path, body) = (
            format!("{source_path}/trust"),
            json!({ "trusted": trusted }),
        );
        let (status, source) = host.request(Method::PUT, &path, Some(body)).await;
        assert_eq!(status, 200);
        assert_eq!(source["revokedAt"].is_null(), trusted);
        source
    };
    trust(&host, true).await;
    let revoked = trust(&host, false).await;
    let file = output.path().join("trakkin.dump");
    let (dump, error) = run(host.command(directory.path()).arg("dump")).await;
    assert!(dump.status.success());
    assert_eq!(error, "");
    fs::write(&file, dump.stdout).unwrap();
    host.save_mapping("example.identities://title/tt0133093 <=> example.registry://movie/604")
        .await;
    let restore = async || run(host.command(directory.path()).arg("restore").arg(&file)).await;
    let (running, error) = restore().await;
    assert!(!running.status.success());
    assert!(error.contains("Stop it first"));
    stop(child).await;

    let new_directory = output.path().join("restored");
    let restored = TestHost::new();
    let input = File::open(&file).unwrap();
    let mut from_input = restored.command(&new_directory);
    let (output, error) = run(from_input.args(["restore", "-"]).stdin(input)).await;
    assert!(output.status.success(), "{error}");
    let child = restored.start(&mut restored.command(&new_directory)).await;
    let mappings = restored.get("/api/v1/mappings").await;
    assert_eq!(mappings["items"][0]["canonicalStatement"], RECORD);
    let retained = &restored.get(sources).await[0];
    assert_eq!(retained["id"], source["id"]);
    assert_eq!(&retained["publisher"], publisher);
    assert_eq!(retained["revokedAt"], revoked["revokedAt"]);
    assert_eq!(
        retained["lastError"],
        "Refresh this provider source after a restore."
    );
    let refresh = format!("{source_path}/refresh");
    let refreshed = restored.request(Method::POST, &refresh, None).await;
    assert_eq!(refreshed.0, 409);
    assert_eq!(refreshed.1["code"], "provider_conflict");
    trust(&restored, true).await;
    stop(child).await;

    // Without a file, it only prepares a data directory that was copied by other means.
    let (existing, error) = restore().await;
    assert!(existing.status.success(), "{error}");
    let used_port = TcpListener::bind(&host.address).unwrap();
    let (copied, error) = run(host.command(directory.path()).arg("restore")).await;
    assert!(copied.status.success(), "{error}");
    drop(used_port);
    let replaced = TestHost::new();
    let child = replaced
        .start(&mut replaced.command(directory.path()))
        .await;
    assert_eq!(replaced.get("/api/v1/mappings").await, mappings);
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn logs_identify_requests_without_private_values_and_do_not_delay_shutdown() {
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let child = host.start(&mut host.command_on(&database)).await;
    let client = Client::new();
    let session = host.admin().await;
    let checked = client
        .post(host.url("/api/v1/mappings/check?token=private-query"))
        .json(&json!({ "text": "fixture://private-record <=> fixture://another-private-record" }))
        .header("cookie", format!("private-cookie=1; {session}"))
        .send()
        .await
        .unwrap();
    assert_eq!(checked.status(), 200);
    let request = checked.headers()["x-request-id"].to_str().unwrap();
    assert!(Uuid::parse_str(request).is_ok());
    let operations = host.get("/api/v1/operations").await;
    assert_eq!(operations["libraries"], json!([]));
    assert!(operations["mappingRevision"].is_string());

    let logs = |path| client.get(host.url(path)).header("cookie", session);
    let download = logs("/api/v1/logs/download").send().await.unwrap();
    assert_eq!(download.status(), 200);
    let download = download.text().await.unwrap();
    let stream = logs("/api/v1/logs/stream").send().await.unwrap();
    assert_eq!(stream.status(), 200);
    stop(child).await;
    drop(stream);
    let file = fs::read_to_string(database.path().join("logs/trakkin.jsonl")).unwrap();
    assert!(file.contains("host runtime stopped"));
    assert!(!file.contains("HTTP drain deadline exceeded"));
    for logs in [&download, &file] {
        assert!(logs.contains(request));
        for private in ["private-cookie", "private-query", "private-record"] {
            assert!(!logs.contains(private), "{private}");
        }
    }
    let records = file.lines().map(serde_json::from_str::<Value>);
    let mut records = records.map(Result::unwrap);
    let started = records.find(|record| {
        record["fields"]["event.name"] == "http.request.started"
            && record["span"]["request.id"] == request
    });
    let started = started.unwrap();
    assert_eq!(started["span"]["http.route"], "/api/v1/mappings/check");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_git_source_is_imported_in_the_background_and_managed_beside_local_mappings() {
    let database = TestDatabase::create().await;
    let server = GitServer::open(database.path()).await;
    let revision = server.commit(RECORD).await;
    let host = TestHost::new();
    let child = host.start(&mut host.command_on(&database)).await;
    let mappings = "/api/v1/mappings";
    let sources = "/api/v1/mappings/sources";
    let initial = host.get("/api/v1/mappings/state").await;
    assert_eq!(initial["records"], "0");
    let page = host.get(sources).await;
    assert_eq!(page["fingerprint"], initial["fingerprint"]);
    let settings = |fingerprint: &Value, enabled: bool| {
        Some(json!({
            "expectedFingerprint": fingerprint,
            "displayName": "Fixture repository",
            "url": server.remote,
            "branch": "main",
            "intervalMinutes": 1,
            "enabled": enabled,
        }))
    };
    let source = settings(&initial["fingerprint"], true);
    let created = host.request(Method::POST, sources, source).await;
    assert_eq!(created.0, 200);
    let imported = async {
        loop {
            let page = host.get(sources).await;
            let mut entries = page["sources"].as_array().unwrap().iter();
            if let Some(source) = entries.find(|source| source["revision"] == revision) {
                break (source.clone(), page["fingerprint"].clone());
            }
            sleep(Duration::from_millis(50)).await;
        }
    };
    let imported = timeout(Duration::from_secs(30), imported).await;
    let (source, fingerprint) = imported.unwrap();
    assert_eq!(host.first_mapping().await, RECORD);
    assert_eq!(source["displayName"], "Fixture repository");
    assert_eq!(source["branch"], "main");
    assert_eq!(source["consecutiveFailures"], 0);
    let id = source["id"].as_str().unwrap();
    let path = format!("{sources}/{id}");
    let settings = settings(&fingerprint, false);
    let (status, disabled) = host.request(Method::PUT, &path, settings).await;
    assert_eq!(status, 200);
    assert_eq!(disabled["records"], "0");
    let cached = host.get(sources).await;
    let cached = find(&cached["sources"], "id", id);
    assert_eq!(cached["cachedRecords"], "1");
    assert_eq!(cached["revision"], revision);

    let invalid = host.request(Method::POST, mappings, None).await;
    assert_eq!(invalid.0, 400);
    let saved = host.save_mapping(RECORD).await;
    assert_eq!(
        (&saved["records"], &saved["active"]),
        (&json!("1"), &json!("1"))
    );
    let outdated = json!({ "expectedFingerprint": fingerprint, "record": RECORD });
    let (status, outdated) = host.request(Method::POST, mappings, Some(outdated)).await;
    assert_eq!(status, 409);
    assert_eq!(outdated["code"], "mappings_changed");
    let export = host.get("/api/v1/mappings/sources/local/export").await;
    assert_eq!(export, format!("{RECORD}\n"));
    let page = host.get(sources).await;
    let local = find(&page["sources"], "id", "local");
    assert_eq!(local["cachedRecords"], "1");

    // Neither a disabled repository nor the local mappings can be refreshed.
    let current = || Some(json!({ "expectedFingerprint": saved["fingerprint"] }));
    for id in [id, "local"] {
        let path = format!("{sources}/{id}/refresh");
        let refreshed = host.request(Method::POST, &path, current()).await;
        assert_eq!(refreshed.0, 400);
    }
    let (status, removed) = host.request(Method::DELETE, &path, current()).await;
    assert_eq!(status, 200);
    assert_eq!(removed["records"], "1");
    stop(child).await;
}
