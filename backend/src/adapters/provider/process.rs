use std::{path::Path, process::Stdio, time::Duration};

use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Child,
    task::JoinHandle,
    time::timeout,
};
use trakkin_provider_sdk::{
    BOOTSTRAP_VERSION, LaunchRequest, LaunchToken, MAXIMUM_BOOTSTRAP_MESSAGE_BYTES,
    control::{
        Client as ControlClient, ClientError, MAXIMUM_CONCURRENT_ASSET_READS, Session,
        model::{Handshake, ReadAssetRequest, ReadAssetResult},
    },
    library::Client as LibraryClient,
    parse_ready_message,
};

use super::{
    AdapterProcessError,
    transport::{self, ProviderChannel},
};
use crate::{
    adapters::contract::{AdapterIdentity, AdapterRetirement},
    models::providers::ProviderLaunchTarget,
};

const READY_TIMEOUT: Duration = Duration::from_secs(5);
const RPC_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const MAXIMUM_PROVIDER_LOG_LINE_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub(super) struct ProviderAssetClient {
    client: ControlClient<ProviderChannel>,
    permits: std::sync::Arc<tokio::sync::Semaphore>,
}

pub(super) struct ProviderProcess {
    artifact_id: uuid::Uuid,
    session: Option<Session>,
    child: Child,
    control: ControlClient<ProviderChannel>,
    library: LibraryClient<ProviderChannel>,
    identity: AdapterIdentity,
    stderr_task: Option<ProviderStderrTask>,
    asset_permits: std::sync::Arc<tokio::sync::Semaphore>,
}

struct ProviderStderrTask(JoinHandle<()>);

impl ProviderAssetClient {
    #[cfg(test)]
    pub(super) async fn read_asset(
        &mut self,
        request: ReadAssetRequest,
        allowed_content_types: &[String],
    ) -> Result<ReadAssetResult, ClientError> {
        let permit = self.reserve().await?;
        self.read_reserved(&permit, request, allowed_content_types)
            .await
    }

    pub(super) async fn reserve(&self) -> Result<tokio::sync::OwnedSemaphorePermit, ClientError> {
        timeout(Duration::from_secs(5), self.permits.clone().acquire_owned())
            .await
            .map_err(|_| {
                ClientError::Transport(tonic::Status::deadline_exceeded(
                    "asset admission timed out",
                ))
            })
            .map(|permit| permit.expect("asset semaphore is never closed"))
    }

    pub(super) async fn read_reserved(
        &mut self,
        _permit: &tokio::sync::OwnedSemaphorePermit,
        request: ReadAssetRequest,
        allowed_content_types: &[String],
    ) -> Result<ReadAssetResult, ClientError> {
        self.client.read_asset(request, allowed_content_types).await
    }
}

impl ProviderProcess {
    #[tracing::instrument(
        name = "provider.launch",
        skip_all,
        fields(
            provider.id = %target.provider_id,
            provider.version = %target.version,
            process.instance.id = %process_instance_id
        )
    )]
    pub(super) async fn launch(
        target: ProviderLaunchTarget,
        process_instance_id: String,
    ) -> Result<Self, AdapterProcessError> {
        if let Err(error) = validate_process_instance_id(&process_instance_id) {
            tracing::warn!(
                launch.stage = "validate",
                error.message = %error,
                "provider launch failed"
            );
            return Err(error);
        }
        let launch_token = generate_launch_token().inspect_err(|error| {
            tracing::warn!(
                launch.stage = "launch_token",
                error.message = %error,
                "provider launch failed"
            );
        })?;
        let launch = LaunchRequest {
            bootstrap_version: BOOTSTRAP_VERSION,
            process_instance_id,
            bind_address: "127.0.0.1:0".to_owned(),
            launch_token,
        };
        let mut child = match spawn_child(&target.executable, &target.working_directory) {
            Ok(child) => child,
            Err(error) => {
                tracing::warn!(
                    launch.stage = "spawn",
                    error.message = %error,
                    "provider launch failed"
                );
                return Err(error);
            }
        };
        let Some(stderr) = child.stderr.take() else {
            tracing::warn!(launch.stage = "stderr_pipe", "provider launch failed");
            return Err(AdapterProcessError::MissingChildPipe("stderr"));
        };
        let stderr_task = ProviderStderrTask(tokio::spawn(forward_provider_stderr(
            stderr,
            target.provider_id.clone(),
            target.version.clone(),
            launch.process_instance_id.clone(),
        )));
        let initialized = initialize_child(&mut child, &launch, &target).await;
        let (control, library, identity, session) = match initialized {
            Ok(initialized) => initialized,
            Err(error) => {
                tracing::warn!(
                    launch.stage = "initialize",
                    error.message = %error,
                    "provider launch failed"
                );
                let _ = force_stop(&mut child, SHUTDOWN_TIMEOUT)
                    .await
                    .inspect_err(|error| {
                        tracing::warn!(%error, "provider cleanup after launch failure failed");
                    });
                stderr_task.finish(SHUTDOWN_TIMEOUT).await;
                return Err(error);
            }
        };
        Ok(Self {
            artifact_id: target.artifact_id,
            session: Some(session),
            child,
            control,
            library,
            identity,
            stderr_task: Some(stderr_task),
            asset_permits: std::sync::Arc::new(tokio::sync::Semaphore::new(
                MAXIMUM_CONCURRENT_ASSET_READS,
            )),
        })
    }

    pub(super) fn take_session(&mut self) -> Session {
        self.session
            .take()
            .expect("a process belongs to one connection")
    }

    pub(super) fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    pub(super) fn asset_client(&self) -> ProviderAssetClient {
        ProviderAssetClient {
            client: self.control.clone(),
            permits: std::sync::Arc::clone(&self.asset_permits),
        }
    }

    pub(super) fn artifact_id(&self) -> uuid::Uuid {
        self.artifact_id
    }

    pub(super) fn client(&mut self) -> &mut ControlClient<ProviderChannel> {
        &mut self.control
    }

    pub(super) fn control_client(&self) -> ControlClient<ProviderChannel> {
        self.control.clone()
    }

    pub(super) fn library_client(&self) -> LibraryClient<ProviderChannel> {
        self.library.clone()
    }

    async fn force_stop(&mut self) -> Result<(), AdapterProcessError> {
        let stopped = force_stop(&mut self.child, SHUTDOWN_TIMEOUT).await;
        self.finish_stderr().await;
        stopped
    }

    #[tracing::instrument(
        name = "provider.retire",
        skip_all,
        fields(
            provider.id = %self.identity.provider_id,
            process.instance.id = %self.identity.process_instance_id
        )
    )]
    pub(super) async fn retire(mut self) -> Result<AdapterRetirement, AdapterProcessError> {
        let shutdown = self
            .control
            .shutdown(None)
            .await
            .map_err(|error| AdapterProcessError::control("Shutdown", error));
        match shutdown {
            Ok(_) => {
                let retirement = match timeout(SHUTDOWN_TIMEOUT, self.child.wait()).await {
                    Ok(Ok(status)) if status.success() => {
                        tracing::info!(retirement.mode = "graceful", "provider retired");
                        Ok(AdapterRetirement::Graceful)
                    }
                    Ok(Ok(status)) => {
                        tracing::warn!(
                            retirement.mode = "unexpected_exit",
                            process.exit_code = status.code(),
                            "provider retirement failed"
                        );
                        Err(AdapterProcessError::UnexpectedExit(status.code()))
                    }
                    Ok(Err(error)) => {
                        let _ = self.force_stop().await;
                        tracing::warn!(
                            retirement.mode = "wait_failed",
                            error.message = %error,
                            "provider retirement failed"
                        );
                        Err(error.into())
                    }
                    Err(_) => {
                        self.force_stop().await?;
                        tracing::warn!(
                            retirement.mode = "forced",
                            retirement.reason = "exit_timeout",
                            "provider was forcefully retired"
                        );
                        Ok(AdapterRetirement::Forced)
                    }
                };
                self.finish_stderr().await;
                retirement
            }
            Err(error) => {
                let reason = if matches!(error, AdapterProcessError::RpcTimeout(_)) {
                    "rpc_timeout"
                } else {
                    "rpc_failed"
                };
                self.force_stop().await?;
                tracing::warn!(
                    retirement.mode = "forced",
                    retirement.reason = reason,
                    "provider was forcefully retired"
                );
                Ok(AdapterRetirement::Forced)
            }
        }
    }

    async fn finish_stderr(&mut self) {
        if let Some(task) = self.stderr_task.take() {
            task.finish(SHUTDOWN_TIMEOUT).await;
        }
    }
}

pub(super) fn validate_process_instance_id(
    process_instance_id: &str,
) -> Result<(), AdapterProcessError> {
    if process_instance_id.is_empty() || process_instance_id.len() > 256 {
        return Err(AdapterProcessError::InvalidProcessInstanceId);
    }
    Ok(())
}

async fn initialize_child(
    child: &mut Child,
    launch: &LaunchRequest,
    target: &ProviderLaunchTarget,
) -> Result<
    (
        ControlClient<ProviderChannel>,
        LibraryClient<ProviderChannel>,
        AdapterIdentity,
        Session,
    ),
    AdapterProcessError,
> {
    let mut stdin = child
        .stdin
        .take()
        .ok_or(AdapterProcessError::MissingChildPipe("stdin"))?;
    let mut payload = serde_json::to_vec(launch)?;
    payload.push(b'\n');
    stdin.write_all(&payload).await?;
    stdin.shutdown().await?;
    drop(stdin);

    let stdout = child
        .stdout
        .take()
        .ok_or(AdapterProcessError::MissingChildPipe("stdout"))?;
    let mut reader = BufReader::new(stdout).take(MAXIMUM_BOOTSTRAP_MESSAGE_BYTES + 1);
    let mut line = String::new();
    let bytes = timeout(READY_TIMEOUT, reader.read_line(&mut line))
        .await
        .map_err(|_| AdapterProcessError::ReadyTimeout)??;
    if bytes == 0 {
        return Err(AdapterProcessError::MissingReadyMessage);
    }
    if bytes as u64 > MAXIMUM_BOOTSTRAP_MESSAGE_BYTES || !line.ends_with('\n') {
        return Err(AdapterProcessError::ReadyMessageTooLarge);
    }
    let (_, address) = parse_ready_message(line.as_bytes(), launch)
        .map_err(|_| AdapterProcessError::InvalidReadyMessage)?;
    let channel = transport::connect(
        address,
        RPC_TIMEOUT,
        &target.provider_id,
        &launch.process_instance_id,
    )
    .await?;
    let token = LaunchToken::new(&launch.launch_token)
        .map_err(|_| AdapterProcessError::InvalidLaunchToken)?;
    let mut control = ControlClient::new(channel.clone(), token.clone(), RPC_TIMEOUT)
        .map_err(|_| AdapterProcessError::InvalidControlConfiguration)?;
    let library = LibraryClient::new(channel, token, RPC_TIMEOUT)
        .with_budgets(Duration::from_secs(20), Duration::from_secs(30));
    let handshake = control
        .handshake(&launch.process_instance_id)
        .await
        .map_err(|error| match error {
            ClientError::Request(_) | ClientError::Response(_) => {
                AdapterProcessError::InvalidHandshake
            }
            error => AdapterProcessError::control("Handshake", error),
        })?;
    validate_handshake(&handshake, target)?;
    let session = control
        .session()
        .await
        .map_err(|error| AdapterProcessError::control("Session", error))?;
    Ok((
        control,
        library,
        AdapterIdentity {
            provider_id: target.provider_id.clone(),
            process_instance_id: handshake.process_instance_id,
        },
        session,
    ))
}

fn spawn_child(executable: &Path, working_directory: &Path) -> Result<Child, AdapterProcessError> {
    Ok(super::sandbox::command(executable)?
        .current_dir(working_directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?)
}

async fn forward_provider_stderr(
    stderr: impl AsyncRead + Unpin,
    provider_id: String,
    provider_version: String,
    process_instance_id: String,
) {
    let mut diagnostics = super::diagnostics::ProviderDiagnostics::new(
        &provider_id,
        &provider_version,
        &process_instance_id,
    );
    let mut stderr = BufReader::new(stderr);
    let mut line = Vec::new();
    let mut oversized = false;
    loop {
        let available = match stderr.fill_buf().await {
            Ok(available) => available,
            Err(error) => {
                tracing::event!(
                    target: "trakkin::provider",
                    tracing::Level::WARN,
                    provider.id = %provider_id,
                    provider.version = %provider_version,
                    process.instance.id = %process_instance_id,
                    error.message = %error,
                    "could not read provider stderr"
                );
                break;
            }
        };
        if available.is_empty() {
            if oversized {
                diagnostics.omit_oversized(MAXIMUM_PROVIDER_LOG_LINE_BYTES + 1);
            } else if !line.is_empty() {
                diagnostics.record(&line);
            }
            break;
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let segment_length = newline.unwrap_or(available.len());
        if !oversized {
            if line.len().saturating_add(segment_length) > MAXIMUM_PROVIDER_LOG_LINE_BYTES {
                oversized = true;
                line.clear();
            } else {
                line.extend_from_slice(&available[..segment_length]);
            }
        }
        let consumed = newline.map_or(segment_length, |position| position + 1);
        stderr.consume(consumed);
        if newline.is_some() {
            if oversized {
                diagnostics.omit_oversized(MAXIMUM_PROVIDER_LOG_LINE_BYTES + 1);
            } else {
                diagnostics.record(&line);
            }
            line.clear();
            oversized = false;
        }
    }
    diagnostics.finish();
}

impl ProviderStderrTask {
    async fn finish(mut self, deadline: Duration) {
        if timeout(deadline, &mut self.0).await.is_err() {
            self.0.abort();
            let _ = (&mut self.0).await;
        }
    }
}

impl Drop for ProviderStderrTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn generate_launch_token() -> Result<String, AdapterProcessError> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(hex::encode(bytes))
}

fn validate_handshake(
    handshake: &Handshake,
    target: &ProviderLaunchTarget,
) -> Result<(), AdapterProcessError> {
    if handshake.provider_id != target.published_id || handshake.provider_version != target.version
    {
        return Err(AdapterProcessError::InvalidHandshake);
    }
    Ok(())
}

async fn force_stop(child: &mut Child, deadline: Duration) -> Result<(), AdapterProcessError> {
    timeout(deadline, child.kill())
        .await
        .map_err(|_| AdapterProcessError::ShutdownTimeout)??;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        io::{self, Write},
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    use tonic::transport::Channel;
    use tracing_subscriber::fmt::MakeWriter;

    use super::{super::transport::instrument_channel, *};

    #[derive(Clone, Default)]
    struct CapturedOutput(Arc<Mutex<Vec<u8>>>);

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

        let output = CapturedOutput::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(output.clone())
            .finish();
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
        .with_subscriber(crate::testing::capture(subscriber))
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
    async fn stalled_asset_reads_are_bounded_without_blocking_control_requests() {
        use axum::{Router, body::Body, http::Response as HttpResponse, routing::post};
        use trakkin_provider_sdk::control::model::{AssetOwner, Key};

        let message = || ReadAssetRequest {
            owner: AssetOwner::Connection,
            asset_key: Key::new("fixture", "icon"),
            maximum_bytes: 1024,
        };

        let (started, mut arrivals) = tokio::sync::mpsc::unbounded_channel();
        let release = Arc::new(tokio::sync::Semaphore::new(0));
        let gate = release.clone();
        let router = Router::new()
            .route(
                "/trakkin.control.v1.ControlService/ReadAsset",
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
        let channel = instrument_channel(channel, "fixture", "asset-concurrency");
        let mut control = ControlClient::new(
            channel,
            LaunchToken::new(&generate_launch_token().unwrap()).unwrap(),
            Duration::from_secs(5),
        )
        .unwrap();
        let reader = ProviderAssetClient {
            client: control.clone(),
            permits: Arc::new(tokio::sync::Semaphore::new(MAXIMUM_CONCURRENT_ASSET_READS)),
        };
        let mut downloads = tokio::task::JoinSet::new();
        for _ in 0..MAXIMUM_CONCURRENT_ASSET_READS {
            let mut reader = reader.clone();
            downloads
                .spawn(async move { reader.read_asset(message(), &["image/png".into()]).await });
        }
        for _ in 0..MAXIMUM_CONCURRENT_ASSET_READS {
            timeout(Duration::from_secs(2), arrivals.recv())
                .await
                .unwrap()
                .unwrap();
        }
        let mut queued = reader.clone();
        let allowed = ["image/png".into()];
        let queued_read = queued.read_asset(message(), &allowed);
        tokio::pin!(queued_read);
        assert!(futures_util::poll!(&mut queued_read).is_pending());
        assert!(arrivals.try_recv().is_err());
        let response = timeout(Duration::from_secs(2), control.health())
            .await
            .unwrap();
        assert!(
            matches!(response, Err(ClientError::Transport(status)) if status.code() == tonic::Code::Unimplemented)
        );
        release.add_permits(MAXIMUM_CONCURRENT_ASSET_READS);
        while let Some(result) = downloads.join_next().await {
            assert!(result.unwrap().is_err());
        }
        release.add_permits(1);
        assert!(queued_read.await.is_err());
        assert_eq!(
            reader.permits.available_permits(),
            MAXIMUM_CONCURRENT_ASSET_READS
        );
        server.abort();
    }

    impl CapturedOutput {
        fn records(&self) -> Vec<serde_json::Value> {
            let output = self.0.lock().expect("captured output lock is available");
            String::from_utf8(output.clone())
                .expect("captured tracing output is UTF-8")
                .lines()
                .map(|line| serde_json::from_str(line).expect("captured tracing record is JSON"))
                .collect()
        }
    }

    struct CapturedWriter(CapturedOutput);

    impl Write for CapturedWriter {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.0
                .0
                .lock()
                .expect("captured output lock is available")
                .extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'writer> MakeWriter<'writer> for CapturedOutput {
        type Writer = CapturedWriter;

        fn make_writer(&'writer self) -> Self::Writer {
            CapturedWriter(self.clone())
        }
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
        let output = CapturedOutput::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(output.clone())
            .finish();
        let _subscriber = tracing::dispatcher::set_default(&crate::testing::capture(subscriber));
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
}
