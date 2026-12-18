use std::{
    path::PathBuf,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use anyhow::{Context, Result, ensure};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::{Request, State},
    http::{HeaderName, HeaderValue, StatusCode},
    response::Response,
    routing::any,
};
use tokio::{
    io::AsyncWriteExt,
    process::Command,
    sync::{Notify, watch},
};

use crate::corpus::git_command;

#[derive(Clone)]
pub struct GitService {
    root: PathBuf,
    pub pause: watch::Sender<bool>,
    pub requested: Arc<Notify>,
    pub response_bytes: Arc<AtomicU64>,
    pub git_micros: Arc<AtomicU64>,
}

impl GitService {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            pause: watch::channel(false).0,
            requested: Arc::default(),
            response_bytes: Arc::default(),
            git_micros: Arc::default(),
        }
    }

    pub fn router(&self, route: &str) -> Router {
        Router::new()
            .route(route, any(git_http))
            .with_state(self.clone())
    }
}

async fn git_http(
    State(service): State<GitService>,
    request: Request,
) -> Result<Response, (StatusCode, String)> {
    let mut pause = service.pause.subscribe();
    loop {
        let paused = *pause.borrow_and_update();
        if !paused {
            break;
        }
        service.requested.notify_one();
        pause
            .changed()
            .await
            .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    }
    let (parts, body) = request.into_parts();
    let body = axum::body::to_bytes(body, 64 * 1024 * 1024)
        .await
        .map_err(|error| (StatusCode::BAD_REQUEST, error.to_string()))?;
    let mut command = Command::from(git_command());
    command
        .args(["-c", "http.receivepack=false", "http-backend"])
        .env("GIT_PROJECT_ROOT", &service.root)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("REQUEST_METHOD", parts.method.as_str())
        .env("PATH_INFO", parts.uri.path())
        .env("QUERY_STRING", parts.uri.query().unwrap_or(""))
        .env(
            "CONTENT_TYPE",
            parts
                .headers
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .unwrap_or(""),
        )
        .env("CONTENT_LENGTH", body.len().to_string())
        .env(
            "HTTP_GIT_PROTOCOL",
            parts
                .headers
                .get("git-protocol")
                .and_then(|value| value.to_str().ok())
                .unwrap_or(""),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let started = Instant::now();
    let (response, size) = serve_git(command, body).await.map_err(|error| {
        eprintln!("Git service failed: {error:#}");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Git service failed".into(),
        )
    })?;
    service
        .response_bytes
        .fetch_add(size as u64, Ordering::Relaxed);
    service
        .git_micros
        .fetch_add(started.elapsed().as_micros() as u64, Ordering::Relaxed);
    Ok(response)
}

async fn serve_git(mut command: Command, body: Bytes) -> Result<(Response, usize)> {
    let mut child = command.spawn()?;
    let mut input = child.stdin.take().context("Missing Git stdin")?;
    let send = async move { input.write_all(&body).await };
    let (_, output) = tokio::try_join!(send, child.wait_with_output())?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut bytes = Bytes::from(output.stdout);
    let boundary = bytes
        .windows(4)
        .position(|part| part == b"\r\n\r\n")
        .context("Missing Git response headers")?;
    let headers = bytes.split_to(boundary + 4);
    let size = bytes.len();
    let mut response = Response::new(Body::from(bytes));
    for line in std::str::from_utf8(&headers[..boundary])?.split("\r\n") {
        let (name, value) = line
            .split_once(':')
            .context("Invalid Git response header")?;
        if name.eq_ignore_ascii_case("status") {
            *response.status_mut() = value
                .split_whitespace()
                .next()
                .context("Missing Git status")?
                .parse()?;
        } else {
            response.headers_mut().append(
                HeaderName::from_bytes(name.as_bytes())?,
                HeaderValue::from_str(value.trim())?,
            );
        }
    }
    Ok((response, size))
}
