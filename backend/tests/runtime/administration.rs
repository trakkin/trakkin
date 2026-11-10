use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use tempfile::tempdir;

use super::{
    available_address, cookie, host_command, json_response, status_code, stop_host,
    wait_until_listening,
};

#[tokio::test(flavor = "multi_thread")]
async fn public_url_mounts_only_the_application_and_scopes_browser_credentials() {
    let directory = tempdir().unwrap();
    let address = available_address();
    let origin = format!("http://{address}");
    let base = format!("{origin}/team/reader");
    let public = "https://app.example/team/reader";
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let host = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_PUBLIC_URL", format!("{public}/"))
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    for path in [
        "/",
        "/activity",
        "/api/v1/auth/session",
        "/team/reader2/api/v1/auth/session",
        "/team/reader/api/missing",
        "/team/reader/_app/missing.js",
    ] {
        assert_eq!(
            status_code(client.get(format!("{origin}{path}"))).await,
            404,
            "{path}"
        );
    }
    let callback = "/callbacks/v1/00000000-0000-0000-0000-000000000001";
    assert_eq!(
        status_code(client.post(format!("{origin}{callback}"))).await,
        404
    );
    assert_eq!(
        status_code(client.post(format!("{base}{callback}"))).await,
        400
    );
    let redirect = client
        .get(format!("{base}?q=a%20b&v=1"))
        .send()
        .await
        .unwrap();
    assert_eq!(redirect.status(), 308);
    assert_eq!(redirect.headers()["location"], "/team/reader/?q=a%20b&v=1");
    let contract = json_response(client.get(format!("{base}/api/v1/openapi.json"))).await;
    assert_eq!(contract["servers"][0]["url"], public);
    assert!(contract["paths"]["/api/v1/auth/session"].is_object());
    let login = |origin| {
        client
            .post(format!("{base}/api/v1/auth/login"))
            .header("origin", origin)
            .json(&json!({"username":"admin","password":super::ADMIN_PASSWORD}))
    };
    let rejected = login("https://other.example").send().await.unwrap();
    assert_eq!(rejected.status(), 403);
    let error: Value = rejected.json().await.unwrap();
    assert_eq!(error["code"], "invalid_origin");
    assert_eq!(
        error["message"],
        format!("Open Trakkin at {public} and try again.")
    );
    let session = login("https://app.example").send().await.unwrap();
    assert_eq!(session.status(), 204);
    let cookie = session.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("; Path=/team/reader; HttpOnly; SameSite=Lax;"));
    assert!(cookie.ends_with("; Secure"));
    assert!(!cookie.contains("Domain="));
    let logout = client
        .post(format!("{base}/api/v1/auth/logout"))
        .header("cookie", cookie.split(';').next().unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(logout.status(), 204);
    assert_eq!(
        logout.headers()["set-cookie"],
        "trakkin_session=; Path=/team/reader; HttpOnly; SameSite=Lax; Max-Age=0; Secure"
    );
    stop_host(host).await;

    let host = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_AUTH_ENABLED", "false")
        .env("TRAKKIN_APP_PUBLIC_URL", format!("{origin}/moved"))
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    let session = json_response(client.get(format!("{origin}/moved/api/v1/auth/session"))).await;
    assert_eq!(session["authenticationDisabled"], true);
    assert_eq!(
        status_code(client.get(format!("{base}/api/v1/auth/session"))).await,
        404
    );
    stop_host(host).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn administrators_manage_users_sessions_and_policy_without_exposing_credentials() {
    let directory = tempdir().unwrap();
    let address = available_address();
    let host = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let api = format!("http://{address}/api/v1");
    let owner = address.admin().await;
    let client = Client::new();
    let admin = |request: RequestBuilder| request.header("cookie", owner);
    let users = format!("{api}/users");
    let list = || admin(client.get(&users));
    let settings = format!("{api}/settings/instance");
    let audit = format!("{api}/admin/audit");
    let sources = format!("{api}/provider-sources");
    let source = &json_response(admin(client.get(&sources))).await[0];
    assert_eq!(
        source["checks"],
        json!({"enabled":true,"intervalMinutes":360})
    );
    let checks = format!("{sources}/{}/checks", source["id"].as_str().unwrap());
    let schedule = json!({"enabled":false,"intervalMinutes":45});
    assert_eq!(
        status_code(admin(client.put(&checks)).json(&json!({"enabled":true,"intervalMinutes":0})))
            .await,
        400
    );
    assert_eq!(
        json_response(admin(client.put(&checks)).json(&schedule)).await["checks"],
        schedule
    );
    assert_eq!(
        json_response(admin(client.get(&sources))).await[0]["checks"],
        schedule
    );
    let create =
        admin(client.post(&users)).json(&json!({"username":"Alice","password":"first password"}));
    assert_eq!(status_code(create).await, 204);
    let accounts = json_response(list()).await;
    let owner_id = accounts[0]["id"].as_str().unwrap();
    let user = format!("{users}/{}", accounts[1]["id"].as_str().unwrap());
    assert_eq!(accounts[1]["name"], "Alice");
    assert_eq!(accounts[1]["activeSessions"], 0);
    assert_eq!(
        status_code(admin(client.delete(format!("{users}/{owner_id}")))).await,
        400
    );
    let policy = |hours, enabled: bool| {
        admin(client.put(&settings)).json(&json!({"options":[
            {"variable":"TRAKKIN_APP_PASSWORD_ENABLED","value":enabled.to_string()},
            {"variable":"TRAKKIN_APP_OIDC_ALLOW_REGISTRATION","value":"false"},
            {"variable":"TRAKKIN_APP_SESSION_LIFETIME","value":format!("{hours}h")}
        ]}))
    };
    assert_eq!(status_code(policy(0, true)).await, 400);
    assert_eq!(status_code(policy(2, false)).await, 400);
    let policy = json_response(policy(2, true)).await;
    let options = policy["options"].as_array().unwrap();
    assert!(options.iter().any(
        |setting| setting["variable"] == "TRAKKIN_APP_SESSION_LIFETIME"
            && setting["value"] == "2h"
            && setting["source"] == "application"
    ));
    assert!(options.iter().any(
        |setting| setting["variable"] == "TRAKKIN_APP_PASSWORD_ENABLED"
            && setting["source"] == "default"
    ));
    let login = |password: &str| {
        client
            .post(format!("{api}/auth/login"))
            .json(&json!({"username":"Alice","password":password}))
    };
    let logged_in = login("first password").send().await.unwrap();
    assert!(
        logged_in.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=7200")
    );
    let member = cookie(&logged_in);
    assert_eq!(
        status_code(
            client
                .put(&checks)
                .header("cookie", &member)
                .json(&schedule)
        )
        .await,
        403
    );
    for path in ["users", "admin/audit"] {
        assert_eq!(
            status_code(
                client
                    .get(format!("{api}/{path}"))
                    .header("cookie", &member)
            )
            .await,
            403
        );
    }
    let active = json_response(list()).await;
    assert!(active[1]["lastSignInAt"].is_number());
    assert_eq!(active[1]["activeSessions"], 1);
    let check = |session: &str| {
        client
            .get(format!("{api}/connections"))
            .header("cookie", session)
    };
    assert_eq!(
        status_code(admin(client.delete(format!("{user}/sessions")))).await,
        204
    );
    assert_eq!(status_code(check(&member)).await, 401);
    let member = cookie(&login("first password").send().await.unwrap());
    assert_eq!(
        status_code(
            admin(client.put(format!("{user}/password")))
                .json(&json!({"password":"second password"}))
        )
        .await,
        204
    );
    assert_eq!(status_code(check(&member)).await, 401);
    assert_eq!(status_code(login("first password")).await, 401);
    let member = cookie(&login("second password").send().await.unwrap());
    let access =
        |disabled| admin(client.put(format!("{user}/access"))).json(&json!({"disabled":disabled}));
    assert_eq!(status_code(access(true)).await, 204);
    assert_eq!(status_code(check(&member)).await, 401);
    assert_eq!(status_code(login("second password")).await, 401);
    assert_eq!(status_code(access(false)).await, 204);
    assert_eq!(status_code(login("second password")).await, 204);
    assert_eq!(status_code(admin(client.delete(&user))).await, 204);
    assert_eq!(json_response(list()).await.as_array().unwrap().len(), 1);
    assert_eq!(status_code(login("second password")).await, 401);
    let events = json_response(admin(client.get(&audit))).await;
    let recent = json_response(admin(client.get(format!("{audit}?limit=2")))).await;
    assert_eq!(recent, json!([events[0], events[1]]));
    assert_eq!(events[0]["action"], "Deleted account");
    assert_eq!(events[0]["target"], "Alice");
    assert_eq!(events[0]["actor"], "admin");
    assert_eq!(events[0]["resource"], "Users");
    assert_eq!(events[0]["status"], 204);
    let request = events[0]["requestId"].as_str().unwrap();
    let related = json_response(admin(client.get(format!("{audit}?search={request}")))).await;
    assert_eq!(related, json!([events[0]]));
    let changes = json_response(admin(client.get(format!(
        "{audit}?resource=Configuration&search=SESSION_LIFETIME&failed=false"
    ))))
    .await;
    assert_eq!(changes[0]["previousValue"], "24h");
    assert_eq!(changes[0]["newValue"], "2h");
    let failures = json_response(admin(
        client.get(format!("{audit}?resource=Users&failed=true")),
    ))
    .await;
    assert_eq!(failures[0]["status"], 400);
    assert!(!events.to_string().contains("second password"));
    assert!(!events.to_string().contains(&member));
    let before = format!("{audit}?before={}", events[0]["id"]);
    assert_eq!(json_response(admin(client.get(before))).await[0], events[1]);
    stop_host(host).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn session_overrides_are_locked_and_background_requests_do_not_extend_idle_time() {
    let directory = tempdir().unwrap();
    let address = available_address();
    let host = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_SESSION_LIFETIME", "never")
        .env("TRAKKIN_APP_IDLE_TIMEOUT", "3s")
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    let api = format!("http://{address}/api/v1");
    let client = Client::new();
    let owner = address.admin().await;
    let get = || {
        client
            .get(format!("{api}/settings/instance"))
            .header("cookie", owner)
    };
    let settings = get().send().await.unwrap();
    assert!(
        settings.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=34560000")
    );
    let options = settings.json::<Value>().await.unwrap();
    assert!(
        options["options"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["variable"] == "TRAKKIN_APP_SESSION_LIFETIME"
                && s["source"] == "environment"
                && s["value"] == "never")
    );
    assert_eq!(
        status_code(
            client
                .put(format!("{api}/settings/instance"))
                .header("cookie", owner)
                .json(
                    &json!({"options":[{"variable":"TRAKKIN_APP_IDLE_TIMEOUT","value":"never"}]})
                )
        )
        .await,
        403
    );
    for _ in 0..2 {
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        assert_eq!(
            status_code(get().header("x-trakkin-background", "true")).await,
            200
        );
    }
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert_eq!(status_code(get()).await, 401);
    stop_host(host).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_the_administrator_password_requires_the_current_secret_and_revokes_other_sessions()
 {
    let directory = tempdir().unwrap();
    let address = available_address();
    let host = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let client = Client::new();
    let api = format!("http://{address}/api/v1");
    let session = address.admin().await;
    let login = |password: &str| {
        client
            .post(format!("{api}/auth/login"))
            .json(&json!({"username":"admin","password":password}))
    };
    let other = cookie(&login(super::ADMIN_PASSWORD).send().await.unwrap());
    let change = |current: &str| {
        client
            .put(format!("{api}/settings/sign-in/password"))
            .header("cookie", session)
            .json(&json!({"currentPassword":current,"password":"replacement passphrase"}))
    };
    assert_eq!(status_code(change("incorrect")).await, 400);
    assert_eq!(status_code(change(super::ADMIN_PASSWORD)).await, 204);
    assert_eq!(status_code(login(super::ADMIN_PASSWORD)).await, 401);
    assert_eq!(status_code(login("replacement passphrase")).await, 204);
    let events = |cookie: &str| {
        client
            .get(format!("{api}/admin/audit"))
            .header("cookie", cookie)
    };
    assert_eq!(status_code(events(&other)).await, 401);
    let records = json_response(events(session)).await;
    assert_eq!(records[0]["action"], "Changed administrator password");
    assert!(!records.to_string().contains("replacement passphrase"));
    stop_host(host).await;

    let restarted = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_INITIAL_ADMIN_USERNAME", "other")
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    assert_eq!(status_code(login(super::ADMIN_PASSWORD)).await, 401);
    assert_eq!(status_code(login("replacement passphrase")).await, 204);
    stop_host(restarted).await;
}
