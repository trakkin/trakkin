use reqwest::Client;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::tempdir;
use trakkin::models::auth::OWNER_ID;
use uuid::Uuid;

use super::{
    available_address, cookie, host_command, isolated, json_response, setup_host, status_code,
    stop_host, unconfigured_host, wait_until_listening,
};

#[tokio::test(flavor = "multi_thread")]
async fn the_setup_code_is_console_only_and_exactly_one_administrator_can_claim_it() {
    let directory = tempdir().unwrap();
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
    assert!(current["user"].is_object());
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
    assert_eq!(session["user"]["id"], OWNER_ID.to_string());
    for field in ["setupRequired", "canDisableAuthentication"] {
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
    for path in ["connections", "provider-sources"] {
        let response = client.get(format!("{api}/{path}")).send().await.unwrap();
        assert_eq!(response.status(), 200, "{path}");
    }
    for path in ["auth/login", "auth/logout", "auth/setup/password"] {
        let response = client.post(format!("{api}/{path}")).send().await.unwrap();
        assert_eq!(response.status(), 403, "{path}");
    }
    let save = || {
        client
            .post(format!("{api}/mappings"))
            .json(&json!({"record": "fixture://book <=> sample://one"}))
    };
    assert_eq!(status_code(save()).await, 400);
    assert_eq!(
        status_code(save().header("origin", "https://other.example")).await,
        403
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn guided_shared_access_requires_the_console_code_and_survives_restart() {
    let directory = tempdir().unwrap();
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

    let (host, code) = setup_host(directory.path(), &address, true).await;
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
    let directory = tempdir().unwrap();
    let address = available_address();
    let client = Client::new();
    let api = format!("http://{address}/api/v1");
    let host = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let session = address.admin().await;
    stop_host(host).await;
    let host = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_AUTH_ENABLED", "false")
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
async fn every_request_needs_a_current_session() {
    let directory = tempdir().unwrap();
    let address = available_address();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let client = Client::new();
    let api = format!("http://{address}/api/v1");
    for path in ["connections", "mappings", "providers", "sync/runs"] {
        assert_eq!(
            status_code(client.get(format!("{api}/{path}"))).await,
            401,
            "{path}"
        );
    }
    let login = || client.post(format!("{api}/auth/login"));
    assert_eq!(
        status_code(
            login()
                .header("origin", "https://other.example")
                .json(&json!({"username": "admin", "password": super::ADMIN_PASSWORD}))
        )
        .await,
        403
    );
    assert_eq!(
        status_code(login().json(&json!({"username": "admin", "password": "wrong"}))).await,
        401
    );
    let session = address.admin().await;
    let connections = || {
        client
            .get(format!("{api}/connections"))
            .header("cookie", session)
    };
    assert_eq!(json_response(connections()).await, json!([]));
    assert_eq!(
        status_code(connections().header("x-trakkin-user", Uuid::new_v4().to_string())).await,
        401
    );
    assert_eq!(
        status_code(
            client
                .post(format!("{api}/auth/logout"))
                .header("cookie", session)
        )
        .await,
        204
    );
    assert_eq!(status_code(connections()).await, 401);
    stop_host(child).await;

    let database = isolated::start(directory.path()).await;
    let pool = database.pool();
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM app_users")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(hash.starts_with("$argon2id$"));
    let token = "ab".repeat(32);
    sqlx::query(
        "INSERT INTO login_sessions (token_hash, user_id, expires_at)
VALUES ($1, $2, now() - INTERVAL '1 hour')",
    )
    .bind(Sha256::digest(&token).as_slice())
    .bind(OWNER_ID)
    .execute(&pool)
    .await
    .unwrap();
    database.shutdown().await.unwrap();
    let child = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    assert_eq!(
        status_code(
            client
                .get(format!("{api}/connections"))
                .header("cookie", format!("trakkin_session={token}"))
        )
        .await,
        401
    );
    stop_host(child).await;
}
