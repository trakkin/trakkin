use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use tempfile::tempdir;

use super::{
    available_address, host_command, json_response, status_code, stop_host, wait_until_listening,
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
        "/catalog",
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
async fn administrators_choose_when_a_source_is_checked() {
    let directory = tempdir().unwrap();
    let address = available_address();
    let host = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let owner = address.admin().await;
    let client = Client::new();
    let admin = |request: RequestBuilder| request.header("cookie", owner);
    let sources = format!("http://{address}/api/v1/provider-sources");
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
    stop_host(host).await;
}
