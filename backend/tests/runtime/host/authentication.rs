use std::{collections::HashMap, fs, path::Path};

use chrono::Utc;
use openidconnect::{
    Audience, EmptyAdditionalClaims, EndUserUsername, IssuerUrl, Nonce, PrivateSigningKey,
    StandardClaims, SubjectIdentifier,
    core::{CoreEdDsaPrivateSigningKey, CoreIdToken, CoreIdTokenClaims, CoreJwsSigningAlgorithm},
};
use reqwest::{Client, Method, RequestBuilder, Response, redirect::Policy};
use serde_json::{Value, json};
use tokio::process::{Child, Command};
use trakkin::models::auth::ADMIN_ID;
use url::Url;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_string_contains, method, path},
};

use super::{ADMIN_PASSWORD, TestHost, cookie, json_response, run, status_code, stop};
use crate::support::{
    connections,
    database::{TestDatabase, prepared_directory},
};

const SIGNING_KEY: &str = "-----BEGIN PRIVATE KEY-----
MC4CAQAwBQYDK2VwBCIEIIEkXracVjSIJ60pNc/1U5FsBpZbJD1WywP7/D03EAcf
-----END PRIVATE KEY-----
";

/// An OpenID Connect provider that confirms the identity each test asks for.
struct Issuer {
    server: MockServer,
    key: CoreEdDsaPrivateSigningKey,
    browser: Client,
}

impl Issuer {
    async fn start() -> Self {
        let server = MockServer::start().await;
        let key = CoreEdDsaPrivateSigningKey::from_ed25519_pem(SIGNING_KEY, None).unwrap();
        let issuer = server.uri();
        let metadata = json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}/authorize"),
            "token_endpoint": format!("{issuer}/token"),
            "jwks_uri": format!("{issuer}/keys"),
            "response_types_supported": ["code"],
            "subject_types_supported": ["public"],
            "id_token_signing_alg_values_supported": ["EdDSA"]
        });
        let keys = json!({ "keys": [key.as_verification_key()] });
        for (route, body) in [
            ("/.well-known/openid-configuration", metadata),
            ("/keys", keys),
        ] {
            Mock::given(path(route))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(&server)
                .await;
        }
        let browser = Client::builder().redirect(Policy::none());
        Self {
            server,
            key,
            browser: browser.build().unwrap(),
        }
    }

    fn client(&self) -> Value {
        json!({ "issuer": self.server.uri(), "clientId": "client", "clientSecret": "secret" })
    }

    /// Follows a sign-in from its start to where it sends the browser. `code` must be new for each
    /// sign-in. An invalid one is named after what is wrong with it.
    async fn sign_in(
        &self,
        base: &str,
        start: RequestBuilder,
        (code, subject): (&str, &str),
        session: Option<&str>,
    ) -> (String, Response) {
        let start = start.send().await.unwrap();
        assert_eq!(start.status(), 200);
        let prefix = Url::parse(base).unwrap().path().to_owned();
        let prefix = prefix.strip_suffix("/api/v1/auth").unwrap();
        let scope = if prefix.is_empty() { "/" } else { prefix };
        let scope = format!("; Path={scope}; HttpOnly;");
        let header = start.headers()["set-cookie"].to_str().unwrap();
        assert!(header.contains(&scope));
        let binding = cookie(&start);
        let url = start.json::<Value>().await.unwrap();
        let url = Url::parse(url["url"].as_str().unwrap()).unwrap();
        let parameters = url.query_pairs().into_owned().collect::<HashMap<_, _>>();
        assert_eq!(parameters["code_challenge_method"], "S256");
        assert_eq!(parameters["redirect_uri"], format!("{base}/oidc/callback"));

        let pick = |wrong, other: &str, expected: &str| {
            if code == wrong { other } else { expected }.to_owned()
        };
        let now = Utc::now();
        let claims = CoreIdTokenClaims::new(
            IssuerUrl::new(self.server.uri()).unwrap(),
            vec![Audience::new(pick("wrong-audience", "other", "client"))],
            now + chrono::Duration::minutes(1),
            now,
            StandardClaims::new(SubjectIdentifier::new(subject.into()))
                .set_preferred_username(Some(EndUserUsername::new("admin".into()))),
            EmptyAdditionalClaims {},
        )
        .set_nonce(Some(Nonce::new(pick(
            "wrong-nonce",
            "different",
            &parameters["nonce"],
        ))));
        let algorithm = CoreJwsSigningAlgorithm::EdDsa;
        let token = CoreIdToken::new(claims, &self.key, algorithm, None, None).unwrap();
        let token = json!({
            "access_token": "access",
            "token_type": "Bearer",
            "id_token": token.to_string()
        });
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("code_verifier="))
            .and(body_string_contains(format!("code={code}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(token))
            .expect(u64::from(code != "wrong-state"))
            .mount(&self.server)
            .await;
        let state = pick("wrong-state", "invalid", &parameters["state"]);
        let callback = async |cookies: &str| {
            let url = format!("{base}/oidc/callback?state={state}&code={code}");
            let response = self.browser.get(url).header("cookie", cookies).send();
            let response = response.await.unwrap();
            let location = response.headers()["location"].to_str().unwrap();
            let location = location.strip_prefix(prefix).unwrap().to_owned();
            (location, response)
        };
        // Only the browser that started the sign-in can finish it, and only once.
        assert_eq!(callback("").await.0, "/activity?signin=failed");
        let cookies = match session {
            Some(session) => format!("{session}; {binding}"),
            None => binding.clone(),
        };
        let finished = callback(&cookies).await;
        for header in finished.1.headers().get_all("set-cookie") {
            assert!(header.to_str().unwrap().contains(&scope));
        }
        assert_eq!(callback(&binding).await.0, "/activity?signin=failed");
        finished
    }
}

/// Starts a host without an administrator and returns the setup code from its console.
async fn start_unclaimed(host: &TestHost, command: &mut Command, data: &Path) -> (Child, String) {
    let console = tempfile::NamedTempFile::new().unwrap();
    command
        .env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD")
        .env_remove("TRAKKIN_APP_INITIAL_ADMIN_USERNAME")
        .env_remove("TRAKKIN_APP_PUBLIC_URL")
        .stderr(console.reopen().unwrap());
    let child = host.start(command).await;
    let output = fs::read_to_string(console.path()).unwrap();
    let mut lines = output.lines();
    let code = lines.find_map(|line| line.strip_prefix("Trakkin setup code: "));
    let code = code.unwrap().to_owned();
    let logs = fs::read_to_string(data.join("logs/trakkin.jsonl")).unwrap();
    assert!(!logs.contains(&code));
    (child, code)
}

async fn assert_shared(client: &Client, api: &str) {
    let response = client.get(format!("{api}/auth/session")).send().await;
    let response = response.unwrap();
    assert!(!response.headers().contains_key("set-cookie"));
    let session = response.json::<Value>().await.unwrap();
    assert_eq!(session["authenticationDisabled"], true);
    assert_eq!(session["user"]["id"], ADMIN_ID.to_string());
    assert_eq!(session["user"]["admin"], true);
    for field in [
        "password",
        "oidc",
        "setupRequired",
        "canDisableAuthentication",
    ] {
        assert_eq!(session[field], false, "{field}");
    }
    let contract = json_response(client.get(format!("{api}/openapi.json"))).await;
    let paths = &contract["paths"];
    assert!(paths["/api/v1/auth/session"].is_object());
    assert!(paths.get("/api/v1/auth/login").is_none());
    let connections = &paths["/api/v1/connections"]["get"];
    assert!(connections.get("security").is_none());
    for path in ["connections", "activity", "provider-sources", "logs"] {
        let request = client.get(format!("{api}/{path}"));
        assert_eq!(status_code(request).await, 200, "{path}");
    }
    for path in [
        "auth/login",
        "auth/logout",
        "auth/oidc",
        "auth/setup/password",
        "users",
        "settings/sign-in/password",
    ] {
        let request = client.post(format!("{api}/{path}"));
        assert_eq!(status_code(request).await, 403, "{path}");
    }
    let check = || {
        client
            .post(format!("{api}/mappings/check"))
            .json(&json!({ "text": "fixture://book <=> sample://one" }))
    };
    assert_eq!(status_code(check()).await, 200);
    let foreign = check().header("origin", "https://other.example");
    assert_eq!(status_code(foreign).await, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_one_person_can_claim_a_new_instance_with_the_latest_setup_code() {
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let start = async || {
        let mut command = host.command_on(&database);
        start_unclaimed(&host, &mut command, database.path()).await
    };
    let (child, old) = start().await;
    stop(child).await;
    let (child, code) = start().await;
    let client = Client::new();
    let base = host.url("/api/v1/auth");
    let session = || client.get(format!("{base}/session"));
    let initial = json_response(session()).await;
    assert_eq!(
        initial,
        json!({
            "user": null,
            "password": false,
            "oidc": false,
            "setupRequired": true,
            "authenticationDisabled": false,
            "canDisableAuthentication": true
        })
    );
    let post = |path: &str, body: Value| client.post(format!("{base}/setup/{path}")).json(&body);
    let verify = |code: &str| post("verify", json!({ "code": code }));
    let create = |code: &str, username: &str, password: &str| {
        let credentials = json!({ "username": username, "password": password });
        post(
            "password",
            json!({ "code": code, "credentials": credentials }),
        )
    };
    let foreign = verify(&code).header("origin", "https://other.example");
    for (request, status) in [
        (verify(&old), 403),
        (foreign, 403),
        (verify(&code), 204),
        (create("", "admin", "wrong password"), 403),
        (create(&code, "admin", "123456é"), 400),
    ] {
        assert_eq!(status_code(request).await, status);
    }
    let (one, two) = tokio::join!(
        create(&code, "one", "1234567é").send(),
        create(&code, "two", "87654321").send()
    );
    let responses = [one.unwrap(), two.unwrap()];
    let mut winners = responses.iter().filter(|response| response.status() == 204);
    let winner = winners.next().unwrap();
    assert!(winners.next().is_none());
    let header = winner.headers()["set-cookie"].to_str().unwrap();
    assert!(header.contains("Secure"));
    let current = json_response(session().header("cookie", cookie(winner))).await;
    assert_eq!(current["user"]["admin"], true);
    assert_eq!(current["setupRequired"], false);
    for request in [
        post("without-authentication", json!({ "code": code })),
        verify(&code),
        create(&code, "other", "third password"),
    ] {
        assert_eq!(status_code(request).await, 403);
    }
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_in_can_be_turned_off_with_the_setup_code_until_the_environment_requires_it() {
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let client = Client::new();
    let api = host.url("/api/v1");
    let disable = |code: &str| {
        client
            .post(format!("{api}/auth/setup/without-authentication"))
            .json(&json!({ "code": code }))
    };
    let mut command = host.command_on(&database);
    let (child, code) = start_unclaimed(&host, &mut command, database.path()).await;
    let foreign = disable(&code).header("origin", "https://other.example");
    for (request, status) in [
        (disable("wrong"), 403),
        (foreign, 403),
        (disable(&code), 204),
        (disable(&code), 403),
    ] {
        assert_eq!(status_code(request).await, status);
    }
    assert_shared(&client, &api).await;
    stop(child).await;

    let mut command = host.command_on(&database);
    command.env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD");
    let child = host.start(&mut command).await;
    assert_shared(&client, &api).await;
    stop(child).await;

    let mut command = host.command_on(&database);
    command.env("TRAKKIN_APP_AUTH_ENABLED", "true");
    let (child, code) = start_unclaimed(&host, &mut command, database.path()).await;
    let status = json_response(client.get(format!("{api}/auth/session"))).await;
    assert_eq!(status["setupRequired"], true);
    assert_eq!(status["canDisableAuthentication"], false);
    assert_eq!(status_code(disable(&code)).await, 403);
    let connections = client.get(format!("{api}/connections"));
    assert_eq!(status_code(connections).await, 401);
    let credentials = json!({ "username": "admin", "password": "testpass" });
    let create = client
        .post(format!("{api}/auth/setup/password"))
        .json(&json!({ "code": code, "credentials": credentials }));
    assert_eq!(status_code(create).await, 204);
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_sign_in_off_in_the_environment_keeps_passwords_but_ends_sessions() {
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let client = Client::new();
    let child = host.start(&mut host.command_on(&database)).await;
    let session = host.admin().await;
    stop(child).await;
    let mut command = host.command_on(&database);
    command
        .env("TRAKKIN_APP_AUTH_ENABLED", "false")
        .env("TRAKKIN_APP_OIDC_ISSUER", "https://unused.example");
    let child = host.start(&mut command).await;
    assert_shared(&client, &host.url("/api/v1")).await;
    stop(child).await;
    let mut command = host.command_on(&database);
    command.env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD");
    let child = host.start(&mut command).await;
    let connections = client.get(host.url("/api/v1/connections"));
    let connections = connections.header("cookie", session);
    assert_eq!(status_code(connections).await, 401);
    let login = client
        .post(host.url("/api/v1/auth/login"))
        .json(&json!({ "username": "admin", "password": ADMIN_PASSWORD }));
    assert_eq!(status_code(login).await, 204);
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn users_only_reach_their_own_data_and_leave_nothing_behind() {
    let database = TestDatabase::create().await;
    let pool = &database.pool;
    let host = TestHost::new();
    let child = host.start(&mut host.command_on(&database)).await;
    let credentials = json!({ "username": "Reader", "password": "test-only reader" });
    let mut injected = credentials.clone();
    injected["userId"] = json!(Uuid::new_v4());
    for (body, status) in [(&injected, 400), (&credentials, 204), (&credentials, 400)] {
        let created = host.request(Method::POST, "/api/v1/users", Some(body.clone()));
        assert_eq!(created.await.0, status);
    }
    let (reader_id, hash) = sqlx::query_as::<_, (Uuid, String)>(
        r#"
SELECT user_id, password_hash FROM login_identities
WHERE provider = 'password' AND subject = 'reader'
"#,
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_ne!(reader_id, ADMIN_ID);
    assert!(hash.starts_with("$argon2id$"));
    let connection = Uuid::new_v4();
    connections::seed(pool, reader_id, connection, "fixture", "disabled").await;
    let secret = Uuid::new_v4();
    sqlx::query(
        r#"
WITH secret AS (
    INSERT INTO encrypted_secrets (
        id, nonce, ciphertext, created_at, updated_at
    ) VALUES ($1, $2, $3, current_timestamp, current_timestamp)
)

INSERT INTO connection_secret_bindings (
    connection_id, setting_key, secret_id, updated_at
) VALUES ($4, 'key', $1, current_timestamp)
"#,
    )
    .bind(secret)
    .bind([0_u8; 24].as_slice())
    .bind([1_u8; 32].as_slice())
    .bind(connection)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        r#"
INSERT INTO notifications (id, user_id, kind, severity, title, message)
VALUES ('private', $1, 'test', 'info', 'Books', 'Book notice'),
('global', NULL, 'test', 'info', 'Admin', 'Admin notice')
"#,
    )
    .bind(reader_id)
    .execute(pool)
    .await
    .unwrap();

    let client = Client::new();
    let api = host.url("/api/v1");
    for path in [
        "connections",
        "notifications",
        "operations",
        "mappings",
        "providers",
        "logs/stream",
        "settings/instance",
        "sync/runs",
    ] {
        let request = client.get(format!("{api}/{path}"));
        let request = request.header("x-trakkin-user", reader_id.to_string());
        assert_eq!(status_code(request).await, 401, "{path}");
    }
    assert_eq!(host.get("/api/v1/connections").await, json!([]));
    let callback = format!("/api/v1/connections/{connection}/callback-endpoint");
    assert_eq!(host.request(Method::GET, &callback, None).await.0, 400);
    let login = || client.post(format!("{api}/auth/login"));
    let foreign = login().header("origin", "https://other.example");
    assert_eq!(status_code(foreign.json(&credentials)).await, 403);
    let wrong = json!({ "username": "Reader", "password": "wrong" });
    assert_eq!(status_code(login().json(&wrong)).await, 401);
    let signed_in = login().json(&credentials).send().await.unwrap();
    assert_eq!(signed_in.status(), 204);
    let reader = cookie(&signed_in);
    let request = |method, path: &str| {
        let request = client.request(method, format!("{api}/{path}"));
        request.header("cookie", &reader)
    };
    let get = |path: &str| request(Method::GET, path);
    let post = |path: &str| request(Method::POST, path);
    let own = json_response(get("connections")).await;
    assert_eq!(own[0]["id"], connection.to_string());
    let missing = get(&format!("activity/{}", Uuid::new_v4()))
        .send()
        .await
        .unwrap();
    assert_eq!(missing.status(), 404);
    assert_eq!(
        missing.json::<serde_json::Value>().await.unwrap()["code"],
        "activity_not_found"
    );
    let spoofed = get("connections").header("x-trakkin-user", Uuid::new_v4().to_string());
    assert_eq!(status_code(spoofed).await, 401);
    for path in [
        "settings/instance",
        "settings/sign-in",
        "logs",
        "logs/download",
        "provider-sources",
    ] {
        assert_eq!(status_code(get(path)).await, 403, "{path}");
    }
    let settings = request(Method::PUT, "settings/instance");
    let settings = settings.json(&json!({ "publicUrl": null }));
    assert_eq!(status_code(settings).await, 403);
    for path in ["users", "mappings", "providers", "provider-sources"] {
        let request = post(path).json(&credentials);
        assert_eq!(status_code(request).await, 403, "{path}");
    }
    for (path, body, status) in [
        ("read", json!(["private", "global"]), 204),
        ("private", json!("read"), 204),
        ("global", json!("dismiss"), 404),
    ] {
        let request = post(&format!("notifications/{path}")).json(&body);
        assert_eq!(status_code(request).await, status, "{path}");
    }
    let notifications = json_response(get("notifications")).await;
    assert_eq!(notifications.as_array().unwrap().len(), 1);
    assert!(notifications[0]["readAt"].is_number());
    assert_eq!(status_code(post("notifications/dismiss")).await, 204);
    let global = host.get("/api/v1/notifications").await;
    assert!(super::find(&global, "id", "global")["readAt"].is_null());
    assert_eq!(status_code(post("auth/logout")).await, 204);
    assert_eq!(status_code(get("connections")).await, 401);

    let user = format!("/api/v1/users/{reader_id}");
    assert_eq!(host.request(Method::DELETE, &user, None).await.0, 204);
    let kept = sqlx::query_scalar::<_, bool>(
        r#"
SELECT
    EXISTS (SELECT 1 FROM connections WHERE id = $1)
    OR EXISTS (SELECT 1 FROM encrypted_secrets WHERE id = $2)
"#,
    )
    .bind(connection)
    .bind(secret)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(!kept);
    sqlx::query("UPDATE login_sessions SET expires_at = current_timestamp - INTERVAL '1 hour'")
        .execute(pool)
        .await
        .unwrap();
    let expired = host.request(Method::GET, "/api/v1/connections", None).await;
    assert_eq!(expired.0, 401);
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sign_in_through_a_provider_needs_a_verified_identity_and_a_usable_method_remains() {
    let issuer = Issuer::start().await;
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let site = host.url("/team/media");
    sqlx::query("UPDATE instance_settings SET public_url = $1 WHERE singleton")
        .bind(&site)
        .execute(&database.pool)
        .await
        .unwrap();
    let mut command = host.command_on(&database);
    command
        .env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD")
        .env_remove("TRAKKIN_APP_PUBLIC_URL")
        .env("TRAKKIN_APP_INITIAL_ADMIN_OIDC_SUBJECT", "owner")
        .env("TRAKKIN_APP_OIDC_ISSUER", issuer.server.uri())
        .env("TRAKKIN_APP_OIDC_CLIENT_ID", "client")
        .env("TRAKKIN_APP_OIDC_CLIENT_SECRET", "secret");
    let child = host.start(&mut command).await;
    let client = Client::new();
    let base = format!("{site}/api/v1/auth");
    let sign_in = |code, subject| {
        let start = client.post(format!("{base}/oidc"));
        issuer.sign_in(&base, start, (code, subject), None)
    };
    for code in ["wrong-state", "wrong-nonce", "wrong-audience"] {
        let (location, _) = sign_in(code, "owner").await;
        assert_eq!(location, "/activity?signin=failed", "{code}");
    }
    let mut users = Vec::new();
    let mut sessions = Vec::new();
    for (code, subject) in [
        ("first", "owner"),
        ("second", "subject"),
        ("third", "subject"),
        ("fourth", "owner"),
    ] {
        let (location, response) = sign_in(code, subject).await;
        assert_eq!(location, "/");
        let session = client.get(format!("{base}/session"));
        let session = json_response(session.header("cookie", cookie(&response))).await;
        assert_eq!(session["user"]["name"], "admin");
        assert_eq!(session["user"]["admin"], subject == "owner");
        assert_eq!(session["password"], false);
        users.push(session["user"].clone());
        sessions.push(cookie(&response));
    }
    assert_eq!((&users[0], &users[1]), (&users[3], &users[2]));
    assert_ne!(users[0], users[1]);
    let (member, owner) = (&sessions[2], &sessions[3]);

    let settings = format!("{site}/api/v1/settings");
    let request = |method, path: &str| {
        let request = client.request(method, format!("{settings}/{path}"));
        request.header("cookie", owner)
    };
    assert_eq!(
        json_response(request(Method::GET, "sign-in")).await,
        json!({
            "hasPassword": false,
            "issuer": issuer.server.uri(),
            "managed": true,
            "ownerLinked": true,
            "clientId": "client",
            "hasSecret": true
        })
    );
    let instance = json_response(request(Method::GET, "instance")).await;
    assert_eq!(instance["publicUrlRequired"], true);
    assert_eq!(instance["publicUrlManaged"], false);
    let update = |body| request(Method::PUT, "instance").json(&body);
    let without_url = update(json!({ "publicUrl": null }));
    assert_eq!(status_code(without_url).await, 400);
    let disconnect = || status_code(request(Method::DELETE, "sign-in/oidc"));
    assert_eq!(disconnect().await, 400);
    let credentials = json!({ "username": "admin", "password": "my backup password" });
    for status in [204, 400] {
        let add = request(Method::POST, "sign-in/password").json(&credentials);
        assert_eq!(status_code(add).await, status);
    }
    let allow_passwords = |allowed: bool| {
        update(json!({ "options": [
            { "variable": "TRAKKIN_APP_PASSWORD_ENABLED", "value": allowed.to_string() },
            { "variable": "TRAKKIN_APP_OIDC_ALLOW_REGISTRATION", "value": "false" }
        ] }))
    };
    assert_eq!(status_code(allow_passwords(false)).await, 200);
    assert_eq!(disconnect().await, 400);
    let login = client.post(format!("{base}/login")).json(&credentials);
    assert_eq!(status_code(login).await, 401);
    for (code, subject, redirect) in [
        ("new", "unregistered", "/activity?signin=failed"),
        ("existing", "subject", "/"),
    ] {
        assert_eq!(sign_in(code, subject).await.0, redirect);
    }
    // The environment provides the client, so it can't be disconnected here.
    assert_eq!(status_code(allow_passwords(true)).await, 200);
    assert_eq!(disconnect().await, 400);
    let session = client.get(format!("{base}/session"));
    let session = json_response(session.header("cookie", member)).await;
    assert!(session["user"].is_object());
    assert_eq!(session["oidc"], true);
    assert_eq!(session["password"], true);
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_can_be_set_up_replaced_and_connected_again_by_the_administrator() {
    let issuer = Issuer::start().await;
    let directory = prepared_directory().await;
    let host = TestHost::new();
    let client = Client::new();
    let origin = host.url("");
    let base = host.url("/api/v1/auth");
    let mut command = host.command(directory.path());
    let (child, code) = start_unclaimed(&host, &mut command, directory.path()).await;
    let status = json_response(client.get(format!("{base}/session"))).await;
    assert_eq!(status["setupRequired"], true);
    assert_eq!(status["oidc"], false);
    assert_eq!(status_code(client.post(format!("{base}/oidc"))).await, 400);
    let setup = client
        .post(format!("{base}/setup/oidc"))
        .header("origin", &origin)
        .json(&json!({ "code": code, "client": issuer.client() }));
    let claimed = issuer.sign_in(&base, setup, ("setup", "owner"), None).await;
    assert_eq!(claimed.0, "/");
    stop(child).await;

    let (output, error) = run(host.command(directory.path()).arg("rotate-master-key")).await;
    assert!(output.status.success(), "{error}");
    let site = host.url("/moved/instance");
    let mut command = host.command(directory.path());
    command
        .env("TRAKKIN_APP_PUBLIC_URL", &site)
        .env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD");
    let child = host.start(&mut command).await;
    let base = format!("{site}/api/v1/auth");
    let settings = format!("{site}/api/v1/settings/sign-in");
    let sign_in = || client.post(format!("{base}/oidc"));
    let moved = issuer.sign_in(&base, sign_in(), ("moved", "owner"), None);
    let owner = cookie(&moved.await.1);
    let member = issuer.sign_in(&base, sign_in(), ("member", "subject"), None);
    let member = cookie(&member.await.1);
    let get_settings = |session: &str| client.get(&settings).header("cookie", session);
    let methods = json_response(get_settings(&owner)).await;
    assert_eq!(methods["managed"], false);
    assert_eq!(methods["ownerLinked"], true);
    let disconnect = || {
        let request = client.delete(format!("{settings}/oidc"));
        status_code(request.header("cookie", &owner))
    };
    assert_eq!(disconnect().await, 400);
    let credentials = json!({ "username": "admin", "password": "my backup password" });
    let add = client.post(format!("{settings}/password"));
    let add = add.header("cookie", &owner).json(&credentials);
    assert_eq!(status_code(add).await, 204);
    assert_eq!(disconnect().await, 204);
    let session = client.get(format!("{base}/session"));
    let session = json_response(session.header("cookie", &member)).await;
    assert!(session["user"].is_null());
    assert_eq!(session["oidc"], false);
    assert_eq!(session["password"], true);
    assert_eq!(status_code(get_settings(&owner)).await, 401);

    let login = client.post(format!("{base}/login")).json(&credentials);
    let admin = cookie(&login.send().await.unwrap());
    let mut without_secret = issuer.client();
    without_secret
        .as_object_mut()
        .unwrap()
        .remove("clientSecret");
    for (code, subject, input, session, location) in [
        (
            "unbound",
            "owner",
            issuer.client(),
            None,
            "/activity?signin=failed",
        ),
        (
            "connected",
            "owner",
            issuer.client(),
            Some(&admin),
            "/admin/configuration",
        ),
        (
            "replaced",
            "subject",
            without_secret.clone(),
            Some(&admin),
            "/admin/configuration?signin=failed",
        ),
        (
            "updated",
            "owner",
            without_secret,
            Some(&admin),
            "/admin/configuration",
        ),
    ] {
        let start = client
            .post(format!("{settings}/oidc"))
            .header("cookie", &admin)
            .header("origin", &origin)
            .json(&input);
        let session = session.map(String::as_str);
        let finished = issuer.sign_in(&base, start, (code, subject), session);
        assert_eq!(finished.await.0, location, "{code}");
    }
    let methods = json_response(get_settings(&admin)).await;
    assert_eq!(methods["hasSecret"], true);
    let linked = issuer.sign_in(&base, sign_in(), ("linked", "owner"), None);
    let linked = cookie(&linked.await.1);
    assert_eq!(status_code(get_settings(&linked)).await, 200);
    stop(child).await;
}
