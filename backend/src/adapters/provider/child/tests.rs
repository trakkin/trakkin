use std::{path::PathBuf, sync::Arc};

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Response as HttpResponse},
    routing::post,
};
use http_body_util::{BodyExt, Full};
use serde_json::{Value, json};
use tonic::{codegen::Bytes, transport::Channel};
use tracing::instrument::WithSubscriber;
use trakkin_provider_sdk::control::ImageReference;

use super::{super::transport::instrument_channel, *};
use crate::testing::capture_logs;

const SERVICE: &str = "/trakkin.control.v1.ControlService";

fn reply(body: Body) -> HttpResponse<Body> {
    HttpResponse::builder()
        .header("content-type", "application/grpc")
        .body(body)
        .unwrap()
}

fn unimplemented() -> HttpResponse<Body> {
    let mut response = reply(Body::empty());
    response
        .headers_mut()
        .insert("grpc-status", "12".parse().unwrap());
    response
}

async fn connect(router: Router) -> ControlClient<ProviderChannel> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let channel = Channel::from_shared(format!("http://{address}"))
        .unwrap()
        .connect()
        .await
        .unwrap();
    ControlClient::new(
        instrument_channel(channel, "fixture", "process-1"),
        LaunchToken::new("identity").unwrap(),
        Duration::from_secs(5),
    )
    .unwrap()
}

async fn read_image(
    mut client: ImageClient,
    request: ReadImageRequest,
) -> Result<Image, ClientError> {
    let permit = client.reserve().await?;
    client.read(&permit, request).await
}

#[tokio::test]
#[cfg(unix)]
async fn forced_retirement_kills_and_reaps_the_direct_child() {
    let mut child = tokio::process::Command::new("/bin/sh")
        .args(["-c", "read line"])
        .stdin(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    assert!(child.id().is_some());
    force_stop(&mut child, Duration::from_secs(1))
        .await
        .unwrap();
    assert!(child.id().is_none());
    assert!(!child.wait().await.unwrap().success());
}

#[tokio::test]
async fn failures_in_stream_trailers_are_logged_with_their_process() {
    let (dispatch, output) = capture_logs("info");
    let health = || async {
        let mut trailers = HeaderMap::new();
        trailers.insert("grpc-status", "14".parse().unwrap());
        trailers.insert("grpc-message", "upstream unavailable".parse().unwrap());
        let body = Full::new(Bytes::new()).with_trailers(async move { Some(Ok(trailers)) });
        reply(Body::new(body))
    };
    let router = Router::new().route(&format!("{SERVICE}/Health"), post(health));
    async {
        let result = connect(router).await.health().await;
        assert!(matches!(
            result,
            Err(ClientError::Transport(status))
                if status.code() == tonic::Code::Unavailable && status.message() == "upstream unavailable"
        ));
    }
    .with_subscriber(dispatch)
    .await;
    let records = output.records();
    let failure = records
        .iter()
        .find(|record| record["fields"]["event.name"] == "provider.rpc_failed")
        .unwrap();
    assert_eq!(failure["span"]["provider.id"], "fixture");
    assert_eq!(failure["span"]["process.instance.id"], "process-1");
}

#[tokio::test]
async fn stalled_image_reads_are_bounded_without_blocking_control_requests() {
    let message = || ReadImageRequest {
        image: ImageReference::ConnectionIcon("icon".into()),
        maximum_bytes: 1024,
    };
    let (started, mut arrivals) = tokio::sync::mpsc::unbounded_channel();
    let release = Arc::new(tokio::sync::Semaphore::new(0));
    let gate = release.clone();
    let read = post(move || {
        let (started, gate) = (started.clone(), gate.clone());
        async move {
            started.send(()).unwrap();
            gate.acquire().await.unwrap().forget();
            unimplemented()
        }
    });
    let router = Router::new()
        .route(&format!("{SERVICE}/ReadImage"), read)
        .fallback(async || unimplemented());
    let mut control = connect(router).await;
    let reader = ImageClient {
        client: control.clone(),
        permits: Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_IMAGE_READS)),
    };
    let mut downloads = tokio::task::JoinSet::new();
    for _ in 0..MAX_CONCURRENT_IMAGE_READS {
        downloads.spawn(read_image(reader.clone(), message()));
    }
    for _ in 0..MAX_CONCURRENT_IMAGE_READS {
        let arrival = timeout(Duration::from_secs(2), arrivals.recv());
        arrival.await.unwrap().unwrap();
    }
    let queued_read = read_image(reader.clone(), message());
    tokio::pin!(queued_read);
    assert!(futures_util::poll!(&mut queued_read).is_pending());
    assert!(arrivals.try_recv().is_err());
    let health = timeout(Duration::from_secs(2), control.health()).await;
    assert!(
        matches!(health.unwrap(), Err(ClientError::Transport(status)) if status.code() == tonic::Code::Unimplemented)
    );
    release.add_permits(MAX_CONCURRENT_IMAGE_READS + 1);
    while let Some(result) = downloads.join_next().await {
        assert!(result.unwrap().is_err());
    }
    assert!(queued_read.await.is_err());
    assert_eq!(
        reader.permits.available_permits(),
        MAX_CONCURRENT_IMAGE_READS
    );
}

#[test]
fn handshake_identity_matches_resolved_installation() {
    let target = ProviderLaunchTarget {
        provider_id: "00000000-0000-0000-0000-000000000001/dev.trakkin.fixture".to_owned(),
        published_id: "dev.trakkin.fixture".to_owned(),
        version: "0.0.0".to_owned(),
        artifact_id: Uuid::nil(),
        executable: PathBuf::from("bin/provider"),
        working_directory: PathBuf::from("."),
    };
    let mut handshake = Handshake {
        provider_id: target.published_id.clone(),
        provider_version: target.version.clone(),
        process_instance_id: "process-1".to_owned(),
        protocol_version: trakkin_provider_sdk::PROTOCOL_VERSION,
    };

    assert!(validate_handshake(&handshake, &target).is_ok());
    handshake.provider_id = "dev.trakkin.other".into();
    assert!(validate_handshake(&handshake, &target).is_err());
    handshake.provider_id.clone_from(&target.published_id);
    handshake.provider_version = "invalid-version".to_owned();
    assert!(matches!(
        validate_handshake(&handshake, &target),
        Err(ProviderProcessError::InvalidHandshake)
    ));
}

#[tokio::test]
async fn provider_stderr_keeps_structured_and_text_lines_and_bounds_their_length() {
    let lines: [(&[u8], &str, Value, Value); 7] = [
        (b"\xff", "WARN", json!({}), Value::Null),
        (
            b"unstructured traceback\r",
            "WARN",
            json!({ "message": "unstructured traceback" }),
            Value::Null,
        ),
        (
            br#"{"level":"INFO","fields":{"message":"Found libraries","library_count":3}}"#,
            "INFO",
            json!({ "message": "Found libraries" }),
            json!({ "fields": { "library_count": 3 } }),
        ),
        (
            br#"{"level":"ERROR","target":"provider::library","fields":{"message":"Read failed","event.name":"request_failed","provider.operation":"Library","request.id":"request-1","failure.code":"rate_limited","error.message":"upstream response details"}}"#,
            "ERROR",
            json!({
                "message": "Read failed",
                "provider.target": "provider::library",
                "provider.event": "request_failed",
                "provider.operation": "Library",
                "provider.request.id": "request-1",
                "failure.code": "rate_limited",
            }),
            json!({ "fields": { "error.message": "upstream response details" } }),
        ),
        (
            br#"{"level":"WARNING","msg":"Go-style warning","request.id":"worker-17","provider.id":"not-the-host-identity","attempt":2}"#,
            "WARN",
            json!({ "message": "Go-style warning", "provider.request.id": "worker-17" }),
            json!({ "attempt": 2, "provider.id": "not-the-host-identity" }),
        ),
        (
            br#"{"level":30,"message":"Numeric level","fields":"opaque"}"#,
            "WARN",
            json!({ "message": "Numeric level" }),
            json!({ "level": 30, "fields": "opaque" }),
        ),
        (
            b"{not valid JSON}",
            "WARN",
            json!({ "message": "{not valid JSON}" }),
            Value::Null,
        ),
    ];
    let oversized = vec![b'x'; MAX_PROVIDER_LOG_LINE_BYTES + 1];
    let mut input = [&oversized[..], b"\n", &oversized, b"\n\r\n   \n"].concat();
    for (line, ..) in &lines {
        input.extend(*line);
        input.push(b'\n');
    }
    let (dispatch, output) = capture_logs("debug");
    let forwarder = forward_provider_stderr(
        input.as_slice(),
        "dev.trakkin.fixture".into(),
        "0.0.0".into(),
        "process-1".into(),
    );
    forwarder.with_subscriber(dispatch).await;

    let records = output.records();
    let named = |name: &str| {
        records
            .iter()
            .filter(|record| record["fields"]["event.name"] == name)
            .collect::<Vec<_>>()
    };
    let omitted = named("provider.diagnostics_omitted");
    assert_eq!(omitted[0]["fields"]["diagnostic.oversized"], 2);
    let diagnostics = named("provider.stderr");
    assert_eq!(diagnostics.len(), lines.len());
    for (record, (_, level, fields, context)) in diagnostics.iter().zip(lines) {
        assert_eq!(record["level"], level);
        let found = &record["fields"];
        for (name, value) in fields.as_object().unwrap() {
            assert_eq!(&found[name], value, "{record}");
        }
        let extra = found.get("provider.context").map(|extra| extra.as_str());
        let extra = extra.map(|extra| serde_json::from_str::<Value>(extra.unwrap()).unwrap());
        assert_eq!(extra.unwrap_or_default(), context, "{record}");
        assert_eq!(found["provider.id"], "dev.trakkin.fixture");
        assert_eq!(found["provider.version"], "0.0.0");
        assert_eq!(found["process.instance.id"], "process-1");
    }
}
