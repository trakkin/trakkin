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
