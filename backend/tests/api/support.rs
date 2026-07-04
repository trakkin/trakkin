use std::{env, fs, sync::Arc};

use axum::{
    Router,
    body::Body,
    http::{Request, header},
};
use http_body_util::BodyExt;
use serde_json::Value;
use tempfile::TempDir;
use tower::ServiceExt;
use trakkin::{Application, http};

pub struct App {
    router: Router,
    data_directory: TempDir,
}

impl App {
    // `FIXTURE` in the configuration stands for the fixture provider's executable.
    pub fn new(connections: &str) -> Self {
        let executable = env::current_exe().unwrap();
        let provider = executable
            .ancestors()
            .nth(2)
            .unwrap()
            .join("examples/fixture-provider");
        let data_directory = tempfile::tempdir().unwrap();
        fs::write(
            data_directory.path().join("connections.toml"),
            connections.replace("FIXTURE", provider.to_str().unwrap()),
        )
        .unwrap();
        let application = Application::new(data_directory.path().to_owned()).unwrap();
        Self {
            router: http::router(Arc::new(application)),
            data_directory,
        }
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

    async fn send(&self, request: Request<Body>) -> (u16, Value) {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status().as_u16();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap())
    }
}
