use std::{env, fs, os::unix::fs::symlink, sync::Arc};

use axum::{
    Router,
    body::Body,
    http::{Request, header},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;
use trakkin::{Application, http};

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
        let application = Application::start(data_directory.path().to_owned(), provider_directory)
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
        connection["id"].as_str().unwrap().to_owned()
    }

    pub fn write(&self, file: &str, text: &str) {
        fs::write(self.data_directory.path().join(file), text).unwrap();
    }

    pub async fn get(&self, path: &str) -> (u16, Value) {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    pub async fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        let request = Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.send(request).await
    }

    pub async fn delete(&self, path: &str) -> (u16, Value) {
        self.send(Request::delete(path).body(Body::empty()).unwrap())
            .await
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
