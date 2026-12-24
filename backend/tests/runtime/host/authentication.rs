use std::collections::HashMap;

use chrono::Utc;
use openidconnect::{
    Audience, EmptyAdditionalClaims, EndUserUsername, IssuerUrl, Nonce, PrivateSigningKey,
    StandardClaims, SubjectIdentifier,
    core::{CoreEdDsaPrivateSigningKey, CoreIdToken, CoreIdTokenClaims, CoreJwsSigningAlgorithm},
};
use reqwest::{Client, Response};
use serde_json::{Value, json};
use url::Url;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_string_contains, method, path},
};

use super::{
    available_address, cookie, host_command, isolated, json_response, request, setup_host,
    status_code, stop_host, unconfigured_host, wait_until_listening,
};
use crate::support::database::prepared_directory;

#[tokio::test(flavor = "multi_thread")]
async fn the_setup_code_is_console_only_and_exactly_one_administrator_can_claim_it() {
    let directory = prepared_directory().await;
    let address = available_address();
    let (host, old) = unconfigured_host(directory.path(), &address).await;
    stop_host(host).await;
    let (host, code) = unconfigured_host(directory.path(), &address).await;
    let client = Client::new();
    let base = format!("http://{address}/api/v1/auth");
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
    let verify = |value: &str| {
        client
            .post(format!("{base}/setup/verify"))
            .json(&json!({"code": value}))
    };
    assert_eq!(status_code(verify(&old)).await, 403);
    assert_eq!(
        status_code(verify(&code).header("origin", "https://other.example")).await,
        403
    );
    assert_eq!(status_code(verify(&code)).await, 204);
    let create = |value: &str, username: &str, password: &str| {
        client.post(format!("{base}/setup/password")).json(
            &json!({"code": value, "credentials": {"username": username, "password": password}}),
        )
    };
    assert_eq!(
        status_code(create("", "admin", "wrong password")).await,
        403
    );
    assert_eq!(status_code(create(&code, "admin", "123456é")).await, 400);
    let (one, two) = tokio::join!(
        create(&code, "one", "1234567é").send(),
        create(&code, "two", "87654321").send()
    );
    let responses = [one.unwrap(), two.unwrap()];
    let mut winners = responses.iter().filter(|r| r.status() == 204);
    let winner = winners.next().unwrap();
    assert!(winners.next().is_none());
    assert!(
        winner.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Secure")
    );
    let current = json_response(session().header("cookie", cookie(winner))).await;
    assert_eq!(current["user"]["admin"], true);
    assert_eq!(current["setupRequired"], false);
    assert_eq!(
        status_code(
            client
                .post(format!("{base}/setup/without-authentication"))
                .json(&json!({"code": code}))
        )
        .await,
        403
    );
    assert_eq!(status_code(verify(&code)).await, 403);
    assert_eq!(
        status_code(create(&code, "other", "third password")).await,
        403
    );
    stop_host(host).await;
    let restarted = host_command(directory.path(), &address)
        .env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD")
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    assert_eq!(json_response(session()).await["setupRequired"], false);
    stop_host(restarted).await;
}

async fn assert_shared(client: &Client, api: &str) {
    let response = client
        .get(format!("{api}/auth/session"))
        .send()
        .await
        .unwrap();
    assert!(!response.headers().contains_key("set-cookie"));
    let session = response.json::<Value>().await.unwrap();
    assert_eq!(session["authenticationDisabled"], true);
    assert_eq!(
        session["user"]["id"],
        trakkin::models::auth::OWNER_ID.to_string()
    );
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
    assert!(
        paths["/api/v1/connections"]["get"]
            .get("security")
            .is_none()
    );
    for path in ["connections", "activity", "provider-sources", "logs"] {
        let response = client.get(format!("{api}/{path}")).send().await.unwrap();
        assert_eq!(response.status(), 200, "{path}");
    }
    for path in [
        "auth/login",
        "auth/logout",
        "auth/oidc",
        "auth/setup/password",
        "users",
        "settings/sign-in/password",
    ] {
        let response = client.post(format!("{api}/{path}")).send().await.unwrap();
        assert_eq!(response.status(), 403, "{path}");
    }
    let check = || {
        client
            .post(format!("{api}/mappings/check"))
            .json(&json!({"text": "fixture://book <=> sample://one"}))
    };
    assert_eq!(status_code(check()).await, 200);
    assert_eq!(
        status_code(check().header("origin", "https://other.example")).await,
        403
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn guided_shared_access_requires_the_console_code_and_survives_restart() {
    let directory = prepared_directory().await;
    let address = available_address();
    let client = Client::new();
    let api = format!("http://{address}/api/v1");
    let disable = |code: &str| {
        client
            .post(format!("{api}/auth/setup/without-authentication"))
            .json(&json!({"code": code}))
    };
    let (host, code) = unconfigured_host(directory.path(), &address).await;
    assert_eq!(status_code(disable("wrong")).await, 403);
    assert_eq!(
        status_code(disable(&code).header("origin", "https://other.example")).await,
        403
    );
    assert_eq!(status_code(disable(&code)).await, 204);
    assert_eq!(status_code(disable(&code)).await, 403);
    assert_shared(&client, &api).await;
    stop_host(host).await;

    let host = host_command(directory.path(), &address)
        .env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD")
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    assert_shared(&client, &api).await;
    stop_host(host).await;

    let (host, code) = setup_host(directory.path(), &address, true, None).await;
    let status = json_response(client.get(format!("{api}/auth/session"))).await;
    assert_eq!(status["setupRequired"], true);
    assert_eq!(status["canDisableAuthentication"], false);
    assert_eq!(status_code(disable(&code)).await, 403);
    assert_eq!(
        status_code(client.get(format!("{api}/connections"))).await,
        401
    );
    let created = client
        .post(format!("{api}/auth/setup/password"))
        .json(&json!({"code": code, "credentials": {"username": "admin", "password": "testpass"}}))
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), 204);
    stop_host(host).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_environment_override_bypasses_login_without_replacing_existing_credentials() {
    let directory = prepared_directory().await;
    let address = available_address();
    let client = Client::new();
    let api = format!("http://{address}/api/v1");
    let host = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let session = address.admin().await;
    stop_host(host).await;
    let host = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_AUTH_ENABLED", "false")
        .env("TRAKKIN_APP_OIDC_ISSUER", "https://unused.example")
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    assert_shared(&client, &api).await;
    stop_host(host).await;
    let host = host_command(directory.path(), &address)
        .env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD")
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    assert_eq!(
        status_code(
            client
                .get(format!("{api}/connections"))
                .header("cookie", session)
        )
        .await,
        401
    );
    let login = client
        .post(format!("{api}/auth/login"))
        .json(&json!({"username": "admin", "password": super::ADMIN_PASSWORD}))
        .send()
        .await
        .unwrap();
    assert_eq!(login.status(), 204);
    stop_host(host).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_isolate_accounts_and_cannot_override_ownership() {
    let directory = prepared_directory().await;
    isolated::start(directory.path())
        .await
        .unwrap()
        .shutdown()
        .await
        .unwrap();
    let address = available_address();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let credentials = json!({"username": "Reader", "password": "test-only reader"});
    let create = || request(&address, "POST", "/api/v1/users", Some(credentials.clone()));
    let injected =
        json!({"username": "Reader", "password": "test-only reader", "userId": Uuid::new_v4()});
    assert_eq!(
        request(&address, "POST", "/api/v1/users", Some(injected))
            .await
            .0,
        400
    );
    assert_eq!(create().await.0, 204);
    assert_eq!(create().await.0, 400);
    stop_host(child).await;

    let database = isolated::start(directory.path()).await.unwrap();
    let pool = database.pool();
    let reader_id: Uuid = sqlx::query_scalar(
        "SELECT user_id FROM login_identities
WHERE provider = 'password' AND subject = 'reader'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_ne!(reader_id, trakkin::models::auth::OWNER_ID);
    let hash: String =
        sqlx::query_scalar("SELECT password_hash FROM login_identities WHERE subject = 'reader'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(hash.starts_with("$argon2id$"));
    let connection = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
)
VALUES ($1, $2, 'fixture', 'Private books', 'disabled', now(), now())",
    )
    .bind(connection)
    .bind(reader_id)
    .execute(&pool)
    .await
    .unwrap();
    let secret = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO encrypted_secrets (id, nonce, ciphertext, created_at, updated_at)
VALUES ($1, $2, $3, now(), now())",
    )
    .bind(secret)
    .bind([0u8; 24].as_slice())
    .bind([1u8; 32].as_slice())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO connection_secret_bindings (
    connection_id, setting_key, secret_id, updated_at
)
VALUES ($1, 'key', $2, now())",
    )
    .bind(connection)
    .bind(secret)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO notifications (
    id, user_id, kind, severity, title, message
)
VALUES ('private', $1, 'test', 'info', 'Books', 'Book notice'),
('global', NULL, 'test', 'info', 'Admin', 'Admin notice')",
    )
    .bind(reader_id)
    .execute(&pool)
    .await
    .unwrap();
    database.shutdown().await.unwrap();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let client = Client::new();
    let api = format!("http://{address}/api/v1");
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
        let res = client
            .get(format!("{api}/{path}"))
            .header("x-trakkin-user", reader_id.to_string())
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 401, "{path}");
    }
    let admin_list = client
        .get(format!("{api}/connections"))
        .header("cookie", address.admin().await)
        .send()
        .await
        .unwrap();
    assert_eq!(admin_list.json::<Value>().await.unwrap(), json!([]));
    assert_eq!(
        request(
            &address,
            "GET",
            &format!("/api/v1/connections/{connection}/callback-endpoint"),
            None
        )
        .await
        .0,
        400
    );
    let login = || client.post(format!("{api}/auth/login"));
    assert_eq!(
        status_code(
            login()
                .header("origin", "https://other.example")
                .json(&credentials)
        )
        .await,
        403
    );
    assert_eq!(
        status_code(login().json(&json!({"username": "Reader", "password": "wrong"}))).await,
        401
    );
    let signed_in = login().json(&credentials).send().await.unwrap();
    assert_eq!(signed_in.status(), 204);
    let reader = cookie(&signed_in);
    let get = |path: &str| {
        client
            .get(format!("{api}/{path}"))
            .header("cookie", &reader)
    };
    let post = |path: &str| {
        client
            .post(format!("{api}/{path}"))
            .header("cookie", &reader)
    };
    assert_eq!(
        json_response(get("connections")).await[0]["displayName"],
        "Private books"
    );
    assert_eq!(
        status_code(get("connections").header("x-trakkin-user", Uuid::new_v4().to_string())).await,
        401
    );
    for path in [
        "settings/instance",
        "settings/sign-in",
        "logs",
        "logs/download",
        "provider-sources",
    ] {
        assert_eq!(status_code(get(path)).await, 403);
    }
    assert_eq!(
        status_code(
            client
                .put(format!("{api}/settings/instance"))
                .header("cookie", &reader)
                .json(&json!({"publicUrl":null}))
        )
        .await,
        403
    );
    for path in ["users", "mappings", "providers", "provider-sources"] {
        assert_eq!(status_code(post(path).json(&credentials)).await, 403);
    }
    assert_eq!(
        status_code(post("notifications/read").json(&json!(["private", "global"]))).await,
        204
    );
    assert_eq!(
        status_code(post("notifications/private").json("read")).await,
        204
    );
    assert_eq!(
        status_code(post("notifications/global").json("dismiss")).await,
        400
    );
    let notices = get("notifications")
        .send()
        .await
        .unwrap()
        .json::<Vec<Value>>()
        .await
        .unwrap();
    assert_eq!(notices.len(), 1);
    assert!(notices[0]["readAt"].is_number());
    assert_eq!(status_code(post("notifications/clear")).await, 204);
    let admin_notices = request(&address, "GET", "/api/v1/notifications", None)
        .await
        .1;
    assert!(
        admin_notices
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["id"] == "global" && n["readAt"].is_null())
    );
    assert_eq!(status_code(post("auth/logout")).await, 204);
    assert_eq!(status_code(get("connections")).await, 401);
    assert_eq!(
        request(
            &address,
            "DELETE",
            &format!("/api/v1/users/{reader_id}"),
            None
        )
        .await
        .0,
        204
    );
    stop_host(child).await;

    let database = isolated::start(directory.path()).await.unwrap();
    let removed: bool = sqlx::query_scalar(
        "
SELECT
    NOT EXISTS (SELECT 1 FROM connections WHERE id = $1)
    AND NOT EXISTS (SELECT 1 FROM encrypted_secrets WHERE id = $2)",
    )
    .bind(connection)
    .bind(secret)
    .fetch_one(&database.pool())
    .await
    .unwrap();
    assert!(removed);
    sqlx::query("UPDATE login_sessions SET expires_at = now() - INTERVAL '1 hour'")
        .execute(&database.pool())
        .await
        .unwrap();
    database.shutdown().await.unwrap();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    assert_eq!(
        request(&address, "GET", "/api/v1/connections", None)
            .await
            .0,
        401
    );
    stop_host(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn oidc_requires_a_browser_bound_single_use_flow_and_verified_identity() {
    oidc_flow(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn guided_oidc_setup_waits_for_a_verified_owner_and_survives_key_rotation() {
    oidc_flow(true).await;
}

async fn authorize(
    server: &MockServer,
    key: &CoreEdDsaPrivateSigningKey,
    client: &Client,
    base: &str,
    start: Response,
    case: &str,
    session: Option<&str>,
) -> Response {
    let subject = match case {
        "new-member" => "unregistered",
        case if case.ends_with("owner") => "owner",
        _ => "subject",
    };
    assert_eq!(start.status(), 200);
    let target = Url::parse(base).unwrap();
    let prefix = target.path().strip_suffix("/api/v1/auth").unwrap();
    let scope = if prefix.is_empty() { "/" } else { prefix };
    let cookie_path = format!("; Path={scope}; HttpOnly;");
    assert!(
        start.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .contains(&cookie_path)
    );
    let binding = cookie(&start);
    let url = start.json::<Value>().await.unwrap();
    let url = Url::parse(url["url"].as_str().unwrap()).unwrap();
    let params: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(params["code_challenge_method"], "S256");
    assert_eq!(params["redirect_uri"], format!("{base}/oidc/callback"));
    let now = Utc::now();
    let claims = CoreIdTokenClaims::new(
        IssuerUrl::new(server.uri()).unwrap(),
        vec![Audience::new(
            if case == "wrong-audience" {
                "other"
            } else {
                "client"
            }
            .into(),
        )],
        now + chrono::Duration::minutes(1),
        now,
        StandardClaims::new(SubjectIdentifier::new(subject.into()))
            .set_preferred_username(Some(EndUserUsername::new("admin".into()))),
        EmptyAdditionalClaims {},
    )
    .set_nonce(Some(Nonce::new(if case == "wrong-nonce" {
        "different".into()
    } else {
        params["nonce"].clone()
    })));
    let id = CoreIdToken::new(claims, key, CoreJwsSigningAlgorithm::EdDsa, None, None).unwrap();
    Mock::given(method("POST"))
        .and(path("/token"))
        .and(body_string_contains("code_verifier="))
        .and(body_string_contains(format!("code={case}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"access_token": "access", "token_type": "Bearer", "id_token": id.to_string()}),
        ))
        .expect(if case == "wrong-state" { 0 } else { 1 })
        .mount(server)
        .await;
    let state = if case == "wrong-state" {
        "invalid"
    } else {
        &params["state"]
    };
    let callback = || client.get(format!("{base}/oidc/callback?state={state}&code={case}"));
    let denied = format!("{prefix}/activity?signin=failed");
    assert_eq!(
        callback().send().await.unwrap().headers()["location"],
        denied
    );

    let cookies = match session {
        Some(session) => format!("{session}; {binding}"),
        None => binding.clone(),
    };
    let response = callback().header("cookie", cookies).send().await.unwrap();
    for header in response.headers().get_all("set-cookie") {
        assert!(header.to_str().unwrap().contains(&cookie_path));
    }
    assert_eq!(
        callback()
            .header("cookie", binding)
            .send()
            .await
            .unwrap()
            .headers()["location"],
        denied
    );
    response
}

async fn oidc_flow(guided: bool) {
    let key = CoreEdDsaPrivateSigningKey::from_ed25519_pem(
        concat!(
            "-----BEGIN PRIVATE KEY-----\n",
            "MC4CAQAwBQYDK2VwBCIEIIEkXracVjSIJ60pNc/1U5FsBpZbJD1WywP7/D03EAcf\n",
            "-----END PRIVATE KEY-----\n",
        ),
        None,
    )
    .unwrap();
    let server = MockServer::start().await;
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
    Mock::given(path("/.well-known/openid-configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(metadata))
        .mount(&server)
        .await;
    Mock::given(path("/keys"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"keys": [key.as_verification_key()]})),
        )
        .mount(&server)
        .await;
    let directory = prepared_directory().await;
    let address = available_address();
    let mut prefix = if guided { "" } else { "/team/media" };
    let (mut child, code) = if guided {
        unconfigured_host(directory.path(), &address).await
    } else {
        let database = isolated::start(directory.path()).await.unwrap();
        sqlx::query("UPDATE instance_settings SET public_url = $1 WHERE singleton")
            .bind(format!("http://{address}{prefix}"))
            .execute(&database.pool())
            .await
            .unwrap();
        database.shutdown().await.unwrap();
        let host = host_command(directory.path(), &address)
            .env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD")
            .env_remove("TRAKKIN_APP_PUBLIC_URL")
            .env("TRAKKIN_APP_INITIAL_ADMIN_OIDC_SUBJECT", "owner")
            .env("TRAKKIN_APP_OIDC_ISSUER", &issuer)
            .env("TRAKKIN_APP_OIDC_CLIENT_ID", "client")
            .env("TRAKKIN_APP_OIDC_CLIENT_SECRET", "secret")
            .spawn()
            .unwrap();
        wait_until_listening(&address).await;
        (host, String::new())
    };
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let mut first = None;
    let mut owner = String::new();
    let mut member = String::new();
    for case in [
        "wrong-state",
        "wrong-nonce",
        "wrong-audience",
        "initial-owner",
        "success",
        "returning",
        "owner",
    ] {
        let base = format!("http://{address}{prefix}/api/v1/auth");
        let setup = guided && owner.is_empty();
        let start = if setup {
            let status = json_response(client.get(format!("{base}/session"))).await;
            assert_eq!(status["setupRequired"], true);
            assert_eq!(status["oidc"], false);
            assert_eq!(status_code(client.post(format!("{base}/oidc"))).await, 400);
            client
                .post(format!("{base}/setup/oidc"))
                .header("origin", format!("http://{address}"))
                .json(&json!({
                    "code": code,
                    "client": { "issuer": issuer, "clientId": "client", "clientSecret": "secret" }
                }))
        } else {
            client.post(format!("{base}/oidc"))
        };
        let start = start.send().await.unwrap();
        let is_owner = case.ends_with("owner");
        let response = authorize(&server, &key, &client, &base, start, case, None).await;
        if case.starts_with("wrong") {
            assert_eq!(
                response.headers()["location"],
                format!("{prefix}/activity?signin=failed")
            );
            continue;
        }
        assert_eq!(response.headers()["location"], format!("{prefix}/"));
        let session = json_response(
            client
                .get(format!("{base}/session"))
                .header("cookie", cookie(&response)),
        )
        .await;
        assert_eq!(session["user"]["name"], "admin");
        assert_eq!(session["password"], false);
        assert_eq!(session["user"]["admin"], is_owner);
        if is_owner {
            owner = cookie(&response);
            if setup {
                stop_host(child).await;
                let rotated = host_command(directory.path(), &address)
                    .arg("rotate-master-key")
                    .status()
                    .await
                    .unwrap();
                assert!(rotated.success());
                prefix = "/moved/instance";
                child = host_command(directory.path(), &address)
                    .env(
                        "TRAKKIN_APP_PUBLIC_URL",
                        format!("http://{address}{prefix}"),
                    )
                    .env_remove("TRAKKIN_APP_INITIAL_ADMIN_PASSWORD")
                    .spawn()
                    .unwrap();
                wait_until_listening(&address).await;
            }
            assert_ne!(first.as_ref(), Some(&session["user"]));
            continue;
        }
        member = cookie(&response);
        assert_eq!(
            first.get_or_insert(session["user"].clone()),
            &session["user"]
        );
    }
    let base = format!("http://{address}{prefix}/api/v1/auth");
    let settings = format!("http://{address}{prefix}/api/v1/settings/sign-in");
    let methods = json_response(client.get(&settings).header("cookie", &owner)).await;
    assert_eq!(
        methods,
        json!({"hasPassword": false, "issuer": issuer, "managed": !guided, "ownerLinked": true,
               "clientId":"client","hasSecret":true})
    );
    if !guided {
        let instance = format!("http://{address}{prefix}/api/v1/settings/instance");
        let current = json_response(client.get(&instance).header("cookie", &owner)).await;
        assert_eq!(current["publicUrlRequired"], true);
        assert_eq!(current["publicUrlManaged"], false);
        assert_eq!(
            status_code(
                client
                    .put(instance)
                    .header("cookie", &owner)
                    .json(&json!({"publicUrl":null}))
            )
            .await,
            400
        );
    }
    let disconnect = || {
        client
            .delete(format!("{settings}/oidc"))
            .header("cookie", &owner)
    };
    assert_eq!(status_code(disconnect()).await, 400);
    let add = || {
        client
            .post(format!("{settings}/password"))
            .header("cookie", &owner)
            .json(&json!({"username": "admin", "password": "my backup password"}))
    };
    assert_eq!(status_code(add()).await, 204);
    assert_eq!(status_code(add()).await, 400);
    let policy = |password: bool| {
        client.put(format!("http://{address}{prefix}/api/v1/settings/instance")).header("cookie", &owner).json(&json!({
            "options": [{"variable":"TRAKKIN_APP_PASSWORD_ENABLED","value":password.to_string()},
            {"variable":"TRAKKIN_APP_OIDC_ALLOW_REGISTRATION","value":"false"}]
        }))
    };
    assert_eq!(status_code(policy(false)).await, 200);
    assert_eq!(status_code(disconnect()).await, 400);
    assert_eq!(
        status_code(
            client
                .post(format!("{base}/login"))
                .json(&json!({"username": "admin", "password": "my backup password"}))
        )
        .await,
        401
    );
    for (case, redirect) in [
        ("new-member", "/activity?signin=failed"),
        ("existing-member", "/"),
    ] {
        let start = client.post(format!("{base}/oidc")).send().await.unwrap();
        let response = authorize(&server, &key, &client, &base, start, case, None).await;
        assert_eq!(
            response.headers()["location"],
            format!("{prefix}{redirect}")
        );
    }
    assert_eq!(status_code(policy(true)).await, 200);
    assert_eq!(
        status_code(disconnect()).await,
        if guided { 204 } else { 400 }
    );
    let current = json_response(
        client
            .get(format!("{base}/session"))
            .header("cookie", &member),
    )
    .await;
    assert_eq!(current["oidc"], !guided);
    assert_eq!(current["user"].is_null(), guided);
    assert_eq!(current["password"], true);
    if guided {
        assert_eq!(
            status_code(client.get(&settings).header("cookie", &owner)).await,
            401
        );
        let local = client
            .post(format!("{base}/login"))
            .json(&json!({"username": "admin", "password": "my backup password"}))
            .send()
            .await
            .unwrap();
        let admin = cookie(&local);
        let connect = || {
            client
                .post(format!("{settings}/oidc"))
                .header("cookie", &admin)
                .header("origin", format!("http://{address}"))
                .json(&json!({"issuer": issuer, "clientId": "client", "clientSecret": "secret"}))
        };
        let unbound = authorize(
            &server,
            &key,
            &client,
            &base,
            connect().send().await.unwrap(),
            "missing-session-owner",
            None,
        )
        .await;
        assert_eq!(
            unbound.headers()["location"],
            format!("{prefix}/activity?signin=failed")
        );
        let linked = authorize(
            &server,
            &key,
            &client,
            &base,
            connect().send().await.unwrap(),
            "connected-owner",
            Some(&admin),
        )
        .await;
        assert_eq!(
            linked.headers()["location"],
            format!("{prefix}/admin/configuration")
        );
        let update = || {
            client
                .post(format!("{settings}/oidc"))
                .header("cookie", &admin)
                .header("origin", format!("http://{address}"))
                .json(&json!({"issuer":issuer,"clientId":"client"}))
        };
        let failed = authorize(
            &server,
            &key,
            &client,
            &base,
            update().send().await.unwrap(),
            "duplicate-subject",
            Some(&admin),
        )
        .await;
        assert_eq!(
            failed.headers()["location"],
            format!("{prefix}/admin/configuration?signin=failed")
        );
        let updated = authorize(
            &server,
            &key,
            &client,
            &base,
            update().send().await.unwrap(),
            "updated-owner",
            Some(&admin),
        )
        .await;
        assert_eq!(
            updated.headers()["location"],
            format!("{prefix}/admin/configuration")
        );
        let methods = json_response(client.get(&settings).header("cookie", &admin)).await;
        assert_eq!(methods["hasSecret"], true);
        let start = client.post(format!("{base}/oidc")).send().await.unwrap();
        let login = authorize(&server, &key, &client, &base, start, "linked-owner", None).await;
        assert_eq!(
            status_code(client.get(&settings).header("cookie", cookie(&login))).await,
            200
        );
    }
    stop_host(child).await;
}
