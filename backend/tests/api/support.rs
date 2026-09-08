use std::{env, fs, os::unix::fs::symlink, sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{Request, header, request::Builder},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::time::sleep;
use tower::ServiceExt;
use trakkin::{Application, Configuration, http};

pub struct App {
    router: Router,
    data_directory: TempDir,
}

impl App {
    pub async fn start() -> Self {
        let executable = env::current_exe().unwrap();
        let fixture = executable
            .ancestors()
            .nth(2)
            .unwrap()
            .join("examples/trakkin-provider-fixture");
        let data_directory = tempfile::tempdir().unwrap();
        let provider_directory = data_directory.path().join("providers");
        fs::create_dir(&provider_directory).unwrap();
        symlink(fixture, provider_directory.join("trakkin-provider-fixture")).unwrap();
        let application = Application::start(Configuration {
            data_directory: data_directory.path().to_owned(),
            database_url: None,
            provider_directory,
        })
        .await
        .unwrap();
        Self {
            router: http::router(Arc::new(application)),
            data_directory,
        }
    }

    pub async fn connect(&self, name: &str, contents: &str) -> String {
        let (status, connection) = self
            .post(
                "/api/v1/connections",
                &json!({
                    "providerId": "fixture",
                    "displayName": name,
                    "settings": { "contents": contents },
                }),
            )
            .await;
        assert_eq!(status, 201, "{connection}");
        let id = connection["id"].as_str().unwrap();
        let (_, sources) = self.get(&format!("/api/v1/connections/{id}/sources")).await;
        for source in sources.as_array().unwrap() {
            self.scanned(source["id"].as_str().unwrap()).await;
        }
        id.to_owned()
    }

    pub async fn source(&self, connection: &str, name: &str) -> String {
        let (status, sources) = self
            .get(&format!("/api/v1/connections/{connection}/sources"))
            .await;
        assert_eq!(status, 200, "{sources}");
        let sources = sources.as_array().unwrap();
        let source = sources.iter().find(|source| source["displayName"] == name);
        source.unwrap()["id"].as_str().unwrap().to_owned()
    }

    pub async fn scan(&self, source: &str) -> Value {
        let path = format!("/api/v1/sources/{source}/scans");
        let (status, scan) = self.post(&path, &Value::Null).await;
        assert_eq!(status, 202, "{scan}");
        self.scanned(source).await
    }

    pub async fn scanned(&self, source: &str) -> Value {
        let path = format!("/api/v1/sources/{source}/scans/latest");
        for _ in 0..200 {
            let (_, scan) = self.get(&path).await;
            if !scan["finishedAt"].is_null() {
                return scan;
            }
            sleep(Duration::from_millis(50)).await;
        }
        panic!("the scan did not finish");
    }

    pub async fn compare(&self, source: &str, destination: &str) -> Value {
        let policy = self.policy(source, destination, true).await;
        self.run(&policy).await
    }

    pub async fn policy(&self, source: &str, destination: &str, requires_review: bool) -> String {
        let (status, policy) = self
            .post(
                "/api/v1/sync/policies",
                &json!({
                    "displayName": "Policy",
                    "source": source,
                    "destination": destination,
                    "requiresReview": requires_review,
                }),
            )
            .await;
        assert_eq!(status, 201, "{policy}");
        policy["id"].as_str().unwrap().to_owned()
    }

    pub async fn run(&self, policy: &str) -> Value {
        let path = format!("/api/v1/sync/policies/{policy}/runs");
        let (status, run) = self.post(&path, &Value::Null).await;
        assert_eq!(status, 202, "{run}");
        self.settled(&run, &["queued", "planning", "applying"])
            .await
    }

    pub async fn apply(&self, run: &Value) -> Value {
        let id = run["id"].as_str().unwrap();
        let (status, run) = self
            .post(&format!("/api/v1/sync/runs/{id}/apply"), &Value::Null)
            .await;
        assert_eq!(status, 200, "{run}");
        self.settled(&run, &["applying"]).await
    }

    pub async fn run_detail(&self, run: &Value, detail: &str) -> Value {
        let id = run["id"].as_str().unwrap();
        let (status, detail) = self.get(&format!("/api/v1/sync/runs/{id}/{detail}")).await;
        assert_eq!(status, 200, "{detail}");
        detail
    }

    async fn settled(&self, run: &Value, busy: &[&str]) -> Value {
        let path = format!("/api/v1/sync/runs/{}", run["id"].as_str().unwrap());
        for _ in 0..200 {
            let (_, run) = self.get(&path).await;
            if !busy.contains(&run["status"].as_str().unwrap()) {
                return run;
            }
            sleep(Duration::from_millis(50)).await;
        }
        panic!("the run did not settle");
    }

    pub fn write(&self, file: &str, text: &str) {
        fs::write(self.data_directory.path().join(file), text).unwrap();
    }

    pub async fn get(&self, path: &str) -> (u16, Value) {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    pub async fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        self.send_json(Request::post(path), body).await
    }

    pub async fn put(&self, path: &str, body: &Value) -> (u16, Value) {
        self.send_json(Request::put(path), body).await
    }

    pub async fn patch(&self, path: &str, body: &Value) -> (u16, Value) {
        self.send_json(Request::patch(path), body).await
    }

    pub async fn delete(&self, path: &str) -> (u16, Value) {
        self.send(Request::delete(path).body(Body::empty()).unwrap())
            .await
    }

    async fn send_json(&self, request: Builder, body: &Value) -> (u16, Value) {
        let request = request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.send(request).await
    }

    async fn send(&self, request: Request<Body>) -> (u16, Value) {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let body = if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        };
        (status, body)
    }
}

pub fn is_completed(item: &Value) -> bool {
    item["fields"][0]
        == json!({
            "field": { "kind": "completed" },
            "value": { "kind": "flag", "value": true },
        })
}
