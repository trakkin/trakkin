use reqwest::{Client, RequestBuilder, redirect::Policy};
use serde_json::{Value, json};

use super::{
    ADMIN_PASSWORD, TestHost, cookie, find, json_response, provider_source, run, status_code, stop,
};
use crate::support::database::TestDatabase;

#[tokio::test(flavor = "multi_thread")]
async fn a_public_url_with_a_path_serves_only_below_it_and_limits_cookies_to_it() {
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let origin = host.url("");
    let base = format!("{origin}/team/reader");
    let public = "https://app.example/team/reader";
    let client = Client::builder().redirect(Policy::none()).build().unwrap();
    let mut command = host.command_on(&database);
    command.env("TRAKKIN_APP_PUBLIC_URL", format!("{public}/"));
    let child = host.start(&mut command).await;
    for path in ["/livez", "/readyz"] {
        let request = client.get(format!("{origin}{path}"));
        assert_eq!(status_code(request).await, 200);
    }
    let (output, _) = run(host.command_on(&database).arg("healthcheck")).await;
    assert!(output.status.success());
    for path in [
        "/",
        "/activity",
        "/api/v1/auth/session",
        "/team/reader2/api/v1/auth/session",
        "/team/reader/api/missing",
        "/team/reader/_app/missing.js",
    ] {
        let request = client.get(format!("{origin}{path}"));
        assert_eq!(status_code(request).await, 404, "{path}");
    }
    let callback = "/callbacks/v1/00000000-0000-0000-0000-000000000001";
    for (base, status) in [(&origin, 404), (&base, 400)] {
        let request = client.post(format!("{base}{callback}"));
        assert_eq!(status_code(request).await, status);
    }
    let redirect = client.get(format!("{base}?q=a%20b&v=1"));
    let redirect = redirect.send().await.unwrap();
    assert_eq!(redirect.status(), 308);
    assert_eq!(redirect.headers()["location"], "/team/reader/?q=a%20b&v=1");
    let contract = json_response(client.get(format!("{base}/api/v1/openapi.json"))).await;
    assert_eq!(contract["servers"][0]["url"], public);
    assert!(contract["paths"]["/api/v1/auth/session"].is_object());
    let login = |origin| {
        client
            .post(format!("{base}/api/v1/auth/login"))
            .header("origin", origin)
            .json(&json!({ "username": "admin", "password": ADMIN_PASSWORD }))
    };
    let rejected = login("https://other.example").send().await.unwrap();
    assert_eq!(rejected.status(), 403);
    let error = rejected.json::<Value>().await.unwrap();
    assert_eq!(error["code"], "invalid_origin");
    assert!(error["message"].as_str().unwrap().contains(public));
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
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_public_url_applies_after_a_restart_unless_the_environment_sets_one() {
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let origin = host.url("");
    let public = format!("{origin}/team/reader");
    let settings = format!("{origin}/api/v1/settings/instance");
    let mounted = format!("{public}/api/v1/settings/instance");
    let client = Client::new();
    let start = async || {
        let mut command = host.command_on(&database);
        host.start(command.env_remove("TRAKKIN_APP_PUBLIC_URL"))
            .await
    };

    let child = start().await;
    let admin = host.admin().await;
    let get = || client.get(&settings).header("cookie", admin);
    let put = |input: Value| client.put(&settings).header("cookie", admin).json(&input);
    let defaults = json_response(get()).await;
    assert_eq!(defaults["activeBindAddress"], host.address);
    assert!(defaults["publicUrl"].is_null());
    let http = json_response(put(json!({ "publicUrl": "http://reader.lan/path" }))).await;
    assert_eq!(http["publicUrl"], "http://reader.lan/path");
    let signed_out = client.put(&settings).json(&json!({ "publicUrl": null }));
    assert_eq!(status_code(signed_out).await, 401);
    assert_eq!(status_code(put(json!({ "bindAddress": null }))).await, 403);
    let pending = json_response(put(json!({ "publicUrl": format!("{public}/") }))).await;
    assert_eq!(pending["publicUrl"], public);
    assert!(pending["activePublicUrl"].is_null());
    for invalid in [
        json!({}),
        json!({ "publicUrl": "https://example.org/path/../other" }),
        json!({ "publicUrl": "ftp://example.org" }),
    ] {
        assert_eq!(status_code(put(invalid)).await, 400);
    }
    assert_eq!(json_response(get()).await, pending);
    // A bundled UI can serve its HTML shell at an unmounted path without a file extension.
    let pending_api = client.get(format!("{public}/api/v1/openapi.json"));
    assert_eq!(status_code(pending_api).await, 404);
    stop(child).await;

    let child = host.start(&mut host.command_on(&database)).await;
    let managed = json_response(get()).await;
    assert_eq!(managed["publicUrlManaged"], true);
    assert_eq!(managed["activePublicUrl"], origin);
    assert_eq!(managed["publicUrl"], origin);
    assert_eq!(status_code(put(json!({ "publicUrl": null }))).await, 403);
    stop(child).await;

    let child = start().await;
    assert_eq!(status_code(get()).await, 404);
    let login = client
        .post(format!("{public}/api/v1/auth/login"))
        .json(&json!({ "username": "admin", "password": ADMIN_PASSWORD }));
    let session = cookie(&login.send().await.unwrap());
    let active = json_response(client.get(&mounted).header("cookie", &session)).await;
    assert_eq!(active["activePublicUrl"], public);
    assert_eq!(active["publicUrl"], public);
    assert_eq!(active["publicUrlManaged"], false);
    let clear = client.put(&mounted).header("cookie", &session);
    let cleared = json_response(clear.json(&json!({ "publicUrl": null }))).await;
    assert_eq!(cleared["activePublicUrl"], public);
    assert!(cleared["publicUrl"].is_null());
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn administrators_manage_users_and_policies_and_the_audit_keeps_no_secrets() {
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let child = host.start(&mut host.command_on(&database)).await;
    let api = host.url("/api/v1");
    let owner = host.admin().await;
    let client = Client::new();
    let admin = |request: RequestBuilder| request.header("cookie", owner);
    let users = format!("{api}/users");
    let list = || json_response(admin(client.get(&users)));
    let settings = format!("{api}/settings/instance");
    let audit = format!("{api}/admin/audit");
    let overview = json_response(admin(client.get(format!("{api}/admin/overview")))).await;
    assert_eq!(overview["embedded"], false);
    assert!(overview["databaseBytes"].as_i64().unwrap() > 0);
    assert_eq!(overview["runningWorkers"], overview["workers"]);

    let sources = format!("{api}/provider-sources");
    let added = admin(client.post(&sources))
        .json(&provider_source())
        .send()
        .await;
    let source = added.unwrap().json::<Value>().await.unwrap();
    assert_eq!(source["intervalMinutes"], 360);
    assert_eq!(source["nextCheckAt"], Value::Null);
    let checks = format!("{sources}/{}/checks", source["id"].as_str().unwrap());
    for invalid in [json!({}), json!({ "intervalMinutes": 0 })] {
        assert_eq!(
            status_code(admin(client.put(&checks)).json(&invalid)).await,
            400
        );
    }
    let schedule = json!({ "intervalMinutes": null });
    let changed = json_response(admin(client.put(&checks)).json(&schedule)).await;
    assert_eq!(changed["intervalMinutes"], Value::Null);
    let listed = json_response(admin(client.get(&sources))).await;
    assert_eq!(listed[0]["intervalMinutes"], Value::Null);
    let unavailable = json!({
        "providerId": "dev.trakkin.fixture",
        "displayName": "Unavailable fixture",
        "settings": [],
        "secrets": [],
    });
    let unavailable = admin(client.post(format!("{api}/connections"))).json(&unavailable);
    assert_eq!(status_code(unavailable).await, 404);

    let alice = json!({ "username": "Alice", "password": "first password" });
    let create = admin(client.post(&users)).json(&alice);
    assert_eq!(status_code(create).await, 204);
    let accounts = list().await;
    let owner_id = accounts[0]["id"].as_str().unwrap();
    let user = format!("{users}/{}", accounts[1]["id"].as_str().unwrap());
    assert_eq!(accounts[1]["name"], "Alice");
    assert_eq!(accounts[1]["activeSessions"], 0);
    let delete_owner = admin(client.delete(format!("{users}/{owner_id}")));
    assert_eq!(status_code(delete_owner).await, 400);
    let policy = |hours, passwords: bool| {
        admin(client.put(&settings)).json(&json!({ "options": [
            { "variable": "TRAKKIN_APP_PASSWORD_ENABLED", "value": passwords.to_string() },
            { "variable": "TRAKKIN_APP_OIDC_ALLOW_REGISTRATION", "value": "false" },
            { "variable": "TRAKKIN_APP_SESSION_LIFETIME", "value": format!("{hours}h") }
        ] }))
    };
    assert_eq!(status_code(policy(0, true)).await, 400);
    assert_eq!(status_code(policy(2, false)).await, 400);
    let options = json_response(policy(2, true)).await["options"].take();
    let lifetime = find(&options, "variable", "TRAKKIN_APP_SESSION_LIFETIME");
    assert_eq!(lifetime["value"], "2h");
    assert_eq!(lifetime["source"], "application");
    let passwords = find(&options, "variable", "TRAKKIN_APP_PASSWORD_ENABLED");
    assert_eq!(passwords["source"], "default");

    let login = |password: &str| {
        client
            .post(format!("{api}/auth/login"))
            .json(&json!({ "username": "Alice", "password": password }))
    };
    let logged_in = login("first password").send().await.unwrap();
    let header = logged_in.headers()["set-cookie"].to_str().unwrap();
    assert!(header.contains("Max-Age=7200"));
    let member = cookie(&logged_in);
    for request in [
        client.put(&checks).json(&schedule),
        client.post(format!("{api}/admin/release")),
        client.get(&users),
        client.get(&audit),
        client.get(format!("{api}/admin/overview")),
    ] {
        assert_eq!(status_code(request.header("cookie", &member)).await, 403);
    }
    let active = list().await;
    assert!(active[1]["lastSignInAt"].is_number());
    assert_eq!(active[1]["activeSessions"], 1);
    let check = |session: &str| {
        let request = client.get(format!("{api}/connections"));
        status_code(request.header("cookie", session))
    };
    let sign_out = admin(client.delete(format!("{user}/sessions")));
    assert_eq!(status_code(sign_out).await, 204);
    assert_eq!(check(&member).await, 401);
    let member = cookie(&login("first password").send().await.unwrap());
    let reset = admin(client.put(format!("{user}/password")));
    let reset = reset.json(&json!({ "password": "second password" }));
    assert_eq!(status_code(reset).await, 204);
    assert_eq!(check(&member).await, 401);
    assert_eq!(status_code(login("first password")).await, 401);
    let member = cookie(&login("second password").send().await.unwrap());
    let access = |disabled| {
        let request = admin(client.put(format!("{user}/access")));
        status_code(request.json(&json!({ "disabled": disabled })))
    };
    assert_eq!(access(true).await, 204);
    assert_eq!(check(&member).await, 401);
    assert_eq!(status_code(login("second password")).await, 401);
    assert_eq!(access(false).await, 204);
    assert_eq!(status_code(login("second password")).await, 204);
    assert_eq!(status_code(admin(client.delete(&user))).await, 204);
    assert_eq!(list().await.as_array().unwrap().len(), 1);
    assert_eq!(status_code(login("second password")).await, 401);

    let search = |query: String| json_response(admin(client.get(format!("{audit}?{query}"))));
    let page = json_response(admin(client.get(&audit))).await;
    let events = &page["events"];
    let recent = search("limit=2".into()).await;
    assert_eq!(recent["events"], json!([events[0], events[1]]));
    assert_eq!(recent["nextCursor"], events[1]["id"]);
    for (field, value) in [
        ("action", "Deleted account"),
        ("target", "Alice"),
        ("actor", "admin"),
        ("resource", "Users"),
    ] {
        assert_eq!(events[0][field], value);
    }
    assert_eq!(events[0]["status"], 204);
    let request = events[0]["requestId"].as_str().unwrap();
    let related = search(format!("search={request}")).await;
    assert_eq!(related["events"], json!([events[0]]));
    let changes = "resource=Configuration&search=SESSION_LIFETIME&failed=false";
    let changes = search(changes.into()).await;
    assert_eq!(changes["events"][0]["previousValue"], "24h");
    assert_eq!(changes["events"][0]["newValue"], "2h");
    let failures = search("resource=Users&failed=true".into()).await;
    assert_eq!(failures["events"][0]["status"], 400);
    let earlier = search(format!("cursor={}", recent["nextCursor"])).await;
    assert_eq!(earlier["events"][0], events[2]);
    assert!(!events.to_string().contains("second password"));
    assert!(!events.to_string().contains(&member));
    assert_eq!(status_code(admin(client.delete(&user))).await, 404);
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_saved_bind_address_and_its_health_check_change_together_after_a_restart() {
    let database = TestDatabase::create().await;
    let (host, other) = (TestHost::new(), TestHost::new());
    sqlx::query("UPDATE instance_settings SET bind_address = $1 WHERE singleton")
        .bind(&host.address)
        .execute(&database.pool)
        .await
        .unwrap();
    let command = || {
        let mut command = host.command_on(&database);
        command
            .env_remove("TRAKKIN_APP_BIND")
            .env_remove("TRAKKIN_APP_PUBLIC_URL")
            .env("TRAKKIN_APP_AUTH_ENABLED", "false");
        command
    };
    let healthy = async || {
        let (output, _) = run(command().arg("healthcheck")).await;
        output.status.success()
    };
    let child = host.start(&mut command()).await;
    let client = Client::new();
    let settings = host.url("/api/v1/settings/instance");
    let set = |address: &str| {
        let input = json!({ "bindAddress": address });
        client.put(&settings).json(&input)
    };
    for address in ["127.0.0.1:0", "https://example.org", "[::1]:98765"] {
        assert_eq!(status_code(set(address)).await, 400);
    }
    let localhost = host.address.replace("127.0.0.1", "localhost");
    let origin = format!("http://{localhost}");
    let local_request = || set(&host.address).header("origin", &origin);
    assert_eq!(status_code(local_request()).await, 403);
    let same_host = local_request().header("host", &localhost);
    assert_eq!(status_code(same_host).await, 200);
    let saved = json_response(set(&other.address)).await;
    assert_eq!(saved["bindAddress"], other.address);
    assert_eq!(saved["activeBindAddress"], host.address);
    assert!(healthy().await);
    stop(child).await;

    let child = other.start(&mut command()).await;
    assert!(healthy().await);
    let settings = other.url("/api/v1/settings/instance");
    let active = json_response(client.get(&settings)).await;
    assert_eq!(active["activeBindAddress"], other.address);
    let reset = client.put(&settings).json(&json!({ "bindAddress": null }));
    assert!(json_response(reset).await["bindAddress"].is_null());
    assert!(healthy().await);
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn background_requests_do_not_keep_an_idle_session_alive() {
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let mut command = host.command_on(&database);
    command
        .env("TRAKKIN_APP_SESSION_LIFETIME", "never")
        .env("TRAKKIN_APP_IDLE_TIMEOUT", "1h");
    let child = host.start(&mut command).await;
    let client = Client::new();
    let session = host.admin().await;
    let settings = host.url("/api/v1/settings/instance");
    let get = || client.get(&settings).header("cookie", session);
    let background = || get().header("x-trakkin-background", "true");
    let current = get().send().await.unwrap();
    let header = current.headers()["set-cookie"].to_str().unwrap();
    assert!(header.contains("Max-Age=34560000"));
    let options = current.json::<Value>().await.unwrap()["options"].take();
    let lifetime = find(&options, "variable", "TRAKKIN_APP_SESSION_LIFETIME");
    assert_eq!(lifetime["source"], "environment");
    assert_eq!(lifetime["value"], "never");
    let timeout = json!({ "variable": "TRAKKIN_APP_IDLE_TIMEOUT", "value": "never" });
    let change = client.put(&settings).header("cookie", session);
    let change = change.json(&json!({ "options": [timeout] }));
    assert_eq!(status_code(change).await, 403);

    let pass_half_an_hour = async || {
        let update =
            "UPDATE login_sessions SET last_active_at = last_active_at - INTERVAL '31 min'";
        let updated = sqlx::query(update).execute(&database.pool).await;
        assert_eq!(updated.unwrap().rows_affected(), 1);
    };
    for request in [get, get] {
        pass_half_an_hour().await;
        assert_eq!(status_code(request()).await, 200);
    }
    pass_half_an_hour().await;
    assert_eq!(status_code(background()).await, 200);
    pass_half_an_hour().await;
    assert_eq!(status_code(get()).await, 401);
    stop(child).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_administrator_password_needs_the_current_one_and_ends_other_sessions() {
    let database = TestDatabase::create().await;
    let host = TestHost::new();
    let child = host.start(&mut host.command_on(&database)).await;
    let client = Client::new();
    let session = host.admin().await;
    let login = |password: &str| {
        let credentials = json!({ "username": "admin", "password": password });
        client
            .post(host.url("/api/v1/auth/login"))
            .json(&credentials)
    };
    let other = cookie(&login(ADMIN_PASSWORD).send().await.unwrap());
    let change = |current: &str| {
        let passwords = json!({
            "currentPassword": current,
            "password": "replacement passphrase"
        });
        let request = client.put(host.url("/api/v1/settings/sign-in/password"));
        request.header("cookie", session).json(&passwords)
    };
    assert_eq!(status_code(change("incorrect")).await, 400);
    assert_eq!(status_code(change(ADMIN_PASSWORD)).await, 204);
    assert_eq!(status_code(login(ADMIN_PASSWORD)).await, 401);
    assert_eq!(status_code(login("replacement passphrase")).await, 204);
    let events = |cookie: &str| {
        let request = client.get(host.url("/api/v1/admin/audit"));
        request.header("cookie", cookie)
    };
    assert_eq!(status_code(events(&other)).await, 401);
    let records = json_response(events(session)).await;
    assert_eq!(
        records["events"][0]["action"],
        "Changed administrator password"
    );
    assert!(!records.to_string().contains("replacement passphrase"));
    stop(child).await;

    // The environment only sets up the first administrator.
    let mut command = host.command_on(&database);
    command.env("TRAKKIN_APP_INITIAL_ADMIN_USERNAME", "other");
    let child = host.start(&mut command).await;
    assert_eq!(status_code(login(ADMIN_PASSWORD)).await, 401);
    assert_eq!(status_code(login("replacement passphrase")).await, 204);
    stop(child).await;
}
