use std::{path::PathBuf, sync::Arc};

use tonic::transport::Channel;

use super::{super::transport::instrument_channel, *};
use crate::testing::capture_logs;

#[tokio::test]
async fn dropping_stderr_forwarder_aborts_its_task() {
    let (owned, released) = tokio::sync::oneshot::channel::<()>();
    let forwarding = ProviderStderrTask(tokio::spawn(async move {
        std::future::pending::<()>().await;
        drop(owned);
    }));
    drop(forwarding);
    assert!(
        timeout(Duration::from_secs(1), released)
            .await
            .unwrap()
            .is_err()
    );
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
async fn grpc_transport_logs_failures_reported_in_stream_trailers() {
    use axum::{Router, body::Body, routing::post};
    use http_body_util::{BodyExt, Full};
    use tonic::codegen::Bytes;
    use tracing::instrument::WithSubscriber;

    let (dispatch, output) = capture_logs("info");
    let router = Router::new().route(
        "/trakkin.control.v1.ControlService/Health",
        post(|| async {
            let mut trailers = axum::http::HeaderMap::new();
            trailers.insert("grpc-status", "14".parse().unwrap());
            trailers.insert("grpc-message", "upstream unavailable".parse().unwrap());
            let body = Full::new(Bytes::new()).with_trailers(async move { Some(Ok(trailers)) });
            axum::http::Response::builder()
                .header("content-type", "application/grpc")
                .body(Body::new(body))
                .unwrap()
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    async {
        let channel = Channel::from_shared(format!("http://{address}"))
            .unwrap()
            .connect()
            .await
            .unwrap();
        let mut client = ControlClient::new(
            instrument_channel(channel, "fixture", "trailer-test"),
            LaunchToken::new("identity").unwrap(),
            Duration::from_secs(2),
        ).unwrap();
        assert!(matches!(
            client.health().await,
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
    assert_eq!(failure["span"]["process.instance.id"], "trailer-test");
    server.abort();
}

#[tokio::test]
async fn stalled_image_reads_are_bounded_without_blocking_control_requests() {
    use axum::{Router, body::Body, http::Response as HttpResponse, routing::post};
    use trakkin_provider_sdk::control::model::ImageReference;

    let message = || ReadImageRequest {
        image: ImageReference::ConnectionIcon("icon".into()),
        maximum_bytes: 1024,
    };

    let (started, mut arrivals) = tokio::sync::mpsc::unbounded_channel();
    let release = Arc::new(tokio::sync::Semaphore::new(0));
    let gate = release.clone();
    let router = Router::new()
        .route(
            "/trakkin.control.v1.ControlService/ReadImage",
            post(move || {
                let started = started.clone();
                let gate = gate.clone();
                async move {
                    started.send(()).unwrap();
                    gate.acquire().await.unwrap().forget();
                    HttpResponse::builder()
                        .header("content-type", "application/grpc")
                        .header("grpc-status", "12")
                        .body(Body::empty())
                        .unwrap()
                }
            }),
        )
        .fallback(|| async {
            HttpResponse::builder()
                .header("content-type", "application/grpc")
                .header("grpc-status", "12")
                .body(Body::empty())
                .unwrap()
        });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let channel = Channel::from_shared(format!("http://{address}"))
        .unwrap()
        .connect()
        .await
        .unwrap();
    let channel = instrument_channel(channel, "fixture", "image-concurrency");
    let mut control = ControlClient::new(
        channel,
        LaunchToken::new(&generate_launch_token().unwrap()).unwrap(),
        Duration::from_secs(5),
    )
    .unwrap();
    let reader = ProviderImageClient {
        client: control.clone(),
        permits: Arc::new(tokio::sync::Semaphore::new(MAXIMUM_CONCURRENT_IMAGE_READS)),
    };
    let mut downloads = tokio::task::JoinSet::new();
    for _ in 0..MAXIMUM_CONCURRENT_IMAGE_READS {
        let mut reader = reader.clone();
        downloads.spawn(async move { reader.read_image(message()).await });
    }
    for _ in 0..MAXIMUM_CONCURRENT_IMAGE_READS {
        timeout(Duration::from_secs(2), arrivals.recv())
            .await
            .unwrap()
            .unwrap();
    }
    let mut queued = reader.clone();
    let queued_read = queued.read_image(message());
    tokio::pin!(queued_read);
    assert!(futures_util::poll!(&mut queued_read).is_pending());
    assert!(arrivals.try_recv().is_err());
    let response = timeout(Duration::from_secs(2), control.health())
        .await
        .unwrap();
    assert!(
        matches!(response, Err(ClientError::Transport(status)) if status.code() == tonic::Code::Unimplemented)
    );
    release.add_permits(MAXIMUM_CONCURRENT_IMAGE_READS);
    while let Some(result) = downloads.join_next().await {
        assert!(result.unwrap().is_err());
    }
    release.add_permits(1);
    assert!(queued_read.await.is_err());
    assert_eq!(
        reader.permits.available_permits(),
        MAXIMUM_CONCURRENT_IMAGE_READS
    );
    server.abort();
}

#[tokio::test]
async fn typed_control_calls_preserve_deadlines() {
    use axum::{Router, routing::post};

    let router = Router::new().route(
        "/trakkin.control.v1.ControlService/Health",
        post(std::future::pending::<()>),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let channel = Channel::from_shared(format!("http://{address}"))
        .unwrap()
        .connect()
        .await
        .unwrap();
    let mut control = ControlClient::new(
        channel,
        LaunchToken::new("identity").unwrap(),
        Duration::from_millis(100),
    )
    .unwrap();
    let error = AdapterProcessError::control("Health", control.health().await.unwrap_err());
    assert!(
        matches!(error, AdapterProcessError::RpcTimeout("Health")),
        "{error:?}"
    );
    server.abort();
}

#[test]
fn handshake_identity_matches_resolved_installation() {
    let target = ProviderLaunchTarget {
        provider_id: "00000000-0000-0000-0000-000000000001/dev.trakkin.fixture".to_owned(),
        published_id: "dev.trakkin.fixture".to_owned(),
        version: "0.0.0".to_owned(),
        artifact_id: uuid::Uuid::nil(),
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
        Err(AdapterProcessError::InvalidHandshake)
    ));
}

#[tokio::test]
async fn provider_stderr_preserves_structured_and_text_errors_and_bounds_lines() {
    let (dispatch, output) = capture_logs("debug");
    let _subscriber = tracing::dispatcher::set_default(&dispatch);
    let (mut writer, reader) = tokio::io::duplex(64);
    let forwarder = forward_provider_stderr(
        reader,
        "dev.trakkin.fixture".to_owned(),
        "0.0.0".to_owned(),
        "process-1".to_owned(),
    );
    let writer = async move {
        for _ in 0..3 {
            writer
                .write_all(&vec![b'x'; MAXIMUM_PROVIDER_LOG_LINE_BYTES + 1])
                .await?;
            writer.write_all(b"\n").await?;
        }
        writer.write_all(&[0xff, b'\n']).await?;
        writer.write_all(b"\r\n   \n").await?;
        writer
            .write_all(b"private unstructured traceback\r\n")
            .await?;
        writer.write_all(b"{\"level\":\"INFO\",\"fields\":{\"message\":\"Found libraries\",\"source_count\":3}}\n").await?;
        writer.write_all(b"{\"level\":\"ERROR\",\"target\":\"provider::library\",\"fields\":{\"message\":\"Read failed\",\"event.name\":\"request_failed\",\"provider.operation\":\"Library\",\"request.id\":\"9be1619b-3c19-4941-b338-02326a266856\",\"failure.code\":\"rate_limited\",\"error.message\":\"upstream response details\"}}\n").await?;
        writer.write_all(b"{\"level\":\"WARNING\",\"msg\":\"Go-style warning\",\"request.id\":\"worker-17\",\"provider.id\":\"not-the-host-identity\",\"attempt\":2}\n").await?;
        writer
            .write_all(b"{\"level\":30,\"message\":\"Numeric level\",\"fields\":\"opaque\"}\n")
            .await?;
        writer.write_all(b"{not valid JSON}\n").await?;
        writer.shutdown().await
    };

    let (writer, ()) = timeout(Duration::from_secs(1), async {
        tokio::join!(writer, forwarder)
    })
    .await
    .expect("provider stderr writer and forwarder do not block");
    writer.expect("provider stderr remains writable after malformed lines");

    let records = output.records();
    assert_eq!(
        records
            .iter()
            .filter(|record| record["level"] == "WARN")
            .count(),
        7
    );
    let summary = records
        .iter()
        .find(|record| record["fields"]["event.name"] == "provider.diagnostics_omitted")
        .unwrap();
    assert_eq!(summary["fields"]["diagnostic.oversized"], 3);
    let diagnostics = records
        .iter()
        .filter(|record| record["fields"]["event.name"] == "provider.stderr")
        .collect::<Vec<_>>();
    assert_eq!(diagnostics.len(), 7);
    assert_eq!(
        diagnostics[1]["fields"]["message"],
        "private unstructured traceback"
    );
    assert_eq!(diagnostics[2]["level"], "INFO");
    assert_eq!(diagnostics[2]["fields"]["message"], "Found libraries");
    let structured: serde_json::Value = serde_json::from_str(
        diagnostics[2]["fields"]["provider.context"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(structured["fields"]["source_count"], 3);
    assert_eq!(diagnostics[3]["level"], "ERROR");
    let fields = &diagnostics[3]["fields"];
    assert_eq!(fields["provider.target"], "provider::library");
    assert_eq!(fields["provider.event"], "request_failed");
    assert_eq!(fields["provider.operation"], "Library");
    assert_eq!(fields["failure.code"], "rate_limited");
    assert_eq!(
        fields["provider.request.id"],
        "9be1619b-3c19-4941-b338-02326a266856"
    );
    assert!(
        diagnostics[3]["fields"]["provider.context"]
            .as_str()
            .unwrap()
            .contains("upstream response details")
    );
    let warning = &diagnostics[4]["fields"];
    assert_eq!(warning["message"], "Go-style warning");
    assert_eq!(warning["provider.request.id"], "worker-17");
    let extra: serde_json::Value =
        serde_json::from_str(warning["provider.context"].as_str().unwrap()).unwrap();
    assert_eq!(extra["attempt"], 2);
    assert_eq!(extra["provider.id"], "not-the-host-identity");
    assert!(extra.get("msg").is_none());
    let numeric = &diagnostics[5];
    assert_eq!(numeric["level"], "WARN");
    let extra: serde_json::Value =
        serde_json::from_str(numeric["fields"]["provider.context"].as_str().unwrap()).unwrap();
    assert_eq!(extra["level"], 30);
    assert_eq!(extra["fields"], "opaque");
    assert_eq!(diagnostics[6]["fields"]["message"], "{not valid JSON}");
    assert!(diagnostics[6]["fields"].get("provider.context").is_none());
    for record in diagnostics {
        assert_eq!(record["fields"]["provider.id"], "dev.trakkin.fixture");
        assert_eq!(record["fields"]["provider.version"], "0.0.0");
        assert_eq!(record["fields"]["process.instance.id"], "process-1");
    }
}
