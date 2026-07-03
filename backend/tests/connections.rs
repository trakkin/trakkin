use std::{env, fs, sync::Arc};

use axum::{Router, body::Body, http::Request};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use trakkin::{connections::Connections, http};

fn app(configuration: &str) -> Router {
    let executable = env::current_exe().unwrap();
    let provider = executable
        .ancestors()
        .nth(2)
        .unwrap()
        .join("examples/fixture-provider");
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("connections.toml"),
        configuration.replace("FIXTURE", provider.to_str().unwrap()),
    )
    .unwrap();
    http::router(Arc::new(Connections::load(directory.path()).unwrap()))
}

async fn get(app: &Router, path: &str) -> (u16, Value) {
    let request = Request::get(path).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn lists_the_items_of_a_connection() {
    let app = app(r#"
        [films]
        name = "Films"
        command = "FIXTURE"
        settings = { films = ["Paprika"] }
    "#);
    assert_eq!(
        get(&app, "/api/v1/connections").await,
        (200, json!([{ "id": "films", "name": "Films" }]))
    );
    assert_eq!(
        get(&app, "/api/v1/connections/films/items").await,
        (
            200,
            json!([{ "key": "paprika", "title": "Paprika", "references": [], "completed": true }])
        )
    );
}

#[tokio::test]
async fn reports_what_went_wrong_with_a_connection() {
    let app = app(r#"
        [signed-out]
        name = "Signed out"
        command = "FIXTURE"
        settings = { films = [] }

        [misconfigured]
        name = "Misconfigured"
        command = "FIXTURE"

        [missing]
        name = "Missing"
        command = "/does/not/exist"
    "#);
    for (id, status, code) in [
        ("signed-out", 502, "provider_authentication_failed"),
        ("misconfigured", 502, "provider_unavailable"),
        ("missing", 502, "provider_unavailable"),
        ("unknown", 404, "connection_not_found"),
    ] {
        let (actual, body) = get(&app, &format!("/api/v1/connections/{id}/items")).await;
        assert_eq!(
            (actual, &body["code"]),
            (status, &json!(code)),
            "{id}: {body}"
        );
    }
}
