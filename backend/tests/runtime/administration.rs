use reqwest::Client;
use serde_json::json;
use tempfile::tempdir;

use super::{
    available_address, host_command, json_response, status_code, stop_host, wait_until_listening,
};

#[tokio::test(flavor = "multi_thread")]
async fn public_url_mounts_only_the_application() {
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
        "/api/v1/providers",
        "/team/reader2/api/v1/providers",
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
    assert!(contract["paths"]["/api/v1/providers"].is_object());
    stop_host(host).await;

    let host = host_command(directory.path(), &address)
        .env("TRAKKIN_APP_PUBLIC_URL", format!("{origin}/moved"))
        .spawn()
        .unwrap();
    wait_until_listening(&address).await;
    assert_eq!(
        json_response(client.get(format!("{origin}/moved/api/v1/providers"))).await,
        json!([])
    );
    assert_eq!(
        status_code(client.get(format!("{base}/api/v1/providers"))).await,
        404
    );
    stop_host(host).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn each_source_has_its_own_check_schedule() {
    let directory = tempdir().unwrap();
    let address = available_address();
    let host = host_command(directory.path(), &address).spawn().unwrap();
    wait_until_listening(&address).await;
    let client = Client::new();
    let sources = format!("http://{address}/api/v1/provider-sources");
    let source = &json_response(client.get(&sources)).await[0];
    assert_eq!(
        source["checks"],
        json!({"enabled":true,"intervalMinutes":360})
    );
    let checks = format!("{sources}/{}/checks", source["id"].as_str().unwrap());
    let schedule = json!({"enabled":false,"intervalMinutes":45});
    assert_eq!(
        status_code(
            client
                .put(&checks)
                .json(&json!({"enabled":true,"intervalMinutes":0}))
        )
        .await,
        400
    );
    assert_eq!(
        json_response(client.put(&checks).json(&schedule)).await["checks"],
        schedule
    );
    assert_eq!(
        json_response(client.get(&sources)).await[0]["checks"],
        schedule
    );
    stop_host(host).await;
}
