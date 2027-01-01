use std::{path::Path, process::Stdio, sync::Arc, time::Duration};

use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Child,
    sync::{OwnedSemaphorePermit, Semaphore},
    task::JoinHandle,
    time::timeout,
};
use trakkin_provider_sdk::{
    BOOTSTRAP_VERSION, ClientError, LaunchRequest, LaunchToken, MAX_BOOTSTRAP_MESSAGE_BYTES,
    control::{
        Client as ControlClient, Handshake, Image, MAX_CONCURRENT_IMAGE_READS, ReadImageRequest,
        Session,
    },
    library::Client as LibraryClient,
    parse_ready_message,
};
use uuid::Uuid;

use super::{
    ProviderProcessError,
    transport::{self, ProviderChannel},
};
use crate::models::providers::ProviderLaunchTarget;

const READY_TIMEOUT: Duration = Duration::from_secs(5);
const RPC_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const IMAGE_ADMISSION_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_PROVIDER_LOG_LINE_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub(super) struct ImageClient {
    client: ControlClient<ProviderChannel>,
    permits: Arc<Semaphore>,
}

/// A running provider program.
pub(super) struct ProviderChild {
    artifact_id: Uuid,
    session: Option<Session>,
    child: Child,
    control: ControlClient<ProviderChannel>,
    library: LibraryClient<ProviderChannel>,
    identity: ProcessIdentity,
    stderr_task: Option<StderrTask>,
    image_permits: Arc<Semaphore>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessIdentity {
    pub provider_id: String,
    pub process_instance_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Retirement {
    Graceful,
    Forced,
}

struct StderrTask(JoinHandle<()>);

impl ImageClient {
    pub(super) async fn reserve(&self) -> Result<OwnedSemaphorePermit, ClientError> {
        timeout(
            IMAGE_ADMISSION_TIMEOUT,
            self.permits.clone().acquire_owned(),
        )
        .await
        .map_err(|_| {
            ClientError::Transport(tonic::Status::deadline_exceeded(
                "image admission timed out",
            ))
        })
        .map(|permit| permit.expect("image semaphore is never closed"))
    }

    pub(super) async fn read(
        &mut self,
        _permit: &OwnedSemaphorePermit,
        request: ReadImageRequest,
    ) -> Result<Image, ClientError> {
        self.client.read_image(request).await
    }
}

impl ProviderChild {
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
    ) -> Result<Self, ProviderProcessError> {
        validate_process_instance_id(&process_instance_id)
            .inspect_err(launch_failed("validate"))?;
        let launch = LaunchRequest {
            bootstrap_version: BOOTSTRAP_VERSION,
            process_instance_id,
            bind_address: "127.0.0.1:0".into(),
            launch_token: generate_launch_token().inspect_err(launch_failed("launch_token"))?,
        };
        let mut child = spawn_child(&target.executable, &target.working_directory)
            .inspect_err(launch_failed("spawn"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or(ProviderProcessError::MissingChildPipe("stderr"))
            .inspect_err(launch_failed("stderr_pipe"))?;
        let stderr_task = StderrTask(tokio::spawn(forward_provider_stderr(
            stderr,
            target.provider_id.clone(),
            target.version.clone(),
            launch.process_instance_id.clone(),
        )));
        let initialized = initialize_child(&mut child, &launch, &target)
            .await
            .inspect_err(launch_failed("initialize"));
        let (control, library, identity, session) = match initialized {
            Ok(initialized) => initialized,
            Err(error) => {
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
            image_permits: Arc::new(Semaphore::new(MAX_CONCURRENT_IMAGE_READS)),
        })
    }

    pub(super) fn exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    pub(super) fn take_session(&mut self) -> Session {
        self.session
            .take()
            .expect("a process belongs to one connection")
    }

    pub(super) fn identity(&self) -> &ProcessIdentity {
        &self.identity
    }

    pub(super) fn image_client(&self) -> ImageClient {
        ImageClient {
            client: self.control.clone(),
            permits: self.image_permits.clone(),
        }
    }

    pub(super) fn artifact_id(&self) -> Uuid {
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

    async fn force_stop(&mut self) -> Result<(), ProviderProcessError> {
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
    pub(super) async fn retire(mut self) -> Result<Retirement, ProviderProcessError> {
        let shutdown = self
            .control
            .shutdown(None)
            .await
            .map_err(|error| ProviderProcessError::control("Shutdown", error));
        match shutdown {
            Ok(_) => {
                let retirement = match timeout(SHUTDOWN_TIMEOUT, self.child.wait()).await {
                    Ok(Ok(status)) if status.success() => {
                        tracing::info!(retirement.mode = "graceful", "provider retired");
                        Ok(Retirement::Graceful)
                    }
                    Ok(Ok(status)) => {
                        tracing::warn!(
                            retirement.mode = "unexpected_exit",
                            process.exit_code = status.code(),
                            "provider retirement failed"
                        );
                        Err(ProviderProcessError::UnexpectedExit(status.code()))
                    }
                    Ok(Err(error)) => {
                        let _ = self.force_stop().await;
                        tracing::warn!(
                            retirement.mode = "wait_failed",
                            %error,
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
                        Ok(Retirement::Forced)
                    }
                };
                self.finish_stderr().await;
                retirement
            }
            Err(error) => {
                let reason = if matches!(error, ProviderProcessError::RpcTimeout(_)) {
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
                Ok(Retirement::Forced)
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
) -> Result<(), ProviderProcessError> {
    if process_instance_id.is_empty() || process_instance_id.len() > 256 {
        return Err(ProviderProcessError::InvalidProcessInstanceId);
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
        ProcessIdentity,
        Session,
    ),
    ProviderProcessError,
> {
    let mut stdin = child
        .stdin
        .take()
        .ok_or(ProviderProcessError::MissingChildPipe("stdin"))?;
    let mut payload = serde_json::to_vec(launch)?;
    payload.push(b'\n');
    stdin.write_all(&payload).await?;
    stdin.shutdown().await?;
    drop(stdin);

    let stdout = child
        .stdout
        .take()
        .ok_or(ProviderProcessError::MissingChildPipe("stdout"))?;
    let mut reader = BufReader::new(stdout).take(MAX_BOOTSTRAP_MESSAGE_BYTES + 1);
    let mut line = String::new();
    let bytes = timeout(READY_TIMEOUT, reader.read_line(&mut line))
        .await
        .map_err(|_| ProviderProcessError::ReadyTimeout)??;
    if bytes == 0 {
        return Err(ProviderProcessError::MissingReadyMessage);
    }
    if bytes as u64 > MAX_BOOTSTRAP_MESSAGE_BYTES || !line.ends_with('\n') {
        return Err(ProviderProcessError::ReadyMessageTooLarge);
    }
    let (_, address) = parse_ready_message(line.as_bytes(), launch)
        .map_err(|_| ProviderProcessError::InvalidReadyMessage)?;
    let channel = transport::connect(
        address,
        RPC_TIMEOUT,
        &target.provider_id,
        &launch.process_instance_id,
    )
    .await?;
    let token = LaunchToken::new(&launch.launch_token)
        .map_err(|_| ProviderProcessError::InvalidLaunchToken)?;
    let mut control = ControlClient::new(channel.clone(), token.clone(), RPC_TIMEOUT)
        .map_err(|_| ProviderProcessError::InvalidControlConfiguration)?;
    let library = LibraryClient::new(channel, token, RPC_TIMEOUT)
        .with_budgets(Duration::from_secs(20), Duration::from_secs(30));
    let handshake = control
        .handshake(&launch.process_instance_id)
        .await
        .map_err(|error| match error {
            ClientError::Request(_) | ClientError::Response(_) => {
                ProviderProcessError::InvalidHandshake
            }
            error => ProviderProcessError::control("Handshake", error),
        })?;
    validate_handshake(&handshake, target)?;
    let session = control
        .session()
        .await
        .map_err(|error| ProviderProcessError::control("Session", error))?;
    Ok((
        control,
        library,
        ProcessIdentity {
            provider_id: target.provider_id.clone(),
            process_instance_id: handshake.process_instance_id,
        },
        session,
    ))
}

fn spawn_child(executable: &Path, working_directory: &Path) -> Result<Child, ProviderProcessError> {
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
                    %error,
                    "could not read provider stderr"
                );
                break;
            }
        };
        if available.is_empty() {
            if oversized {
                diagnostics.omit_oversized(MAX_PROVIDER_LOG_LINE_BYTES + 1);
            } else if !line.is_empty() {
                diagnostics.record(&line);
            }
            break;
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let segment_length = newline.unwrap_or(available.len());
        if !oversized {
            if line.len().saturating_add(segment_length) > MAX_PROVIDER_LOG_LINE_BYTES {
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
                diagnostics.omit_oversized(MAX_PROVIDER_LOG_LINE_BYTES + 1);
            } else {
                diagnostics.record(&line);
            }
            line.clear();
            oversized = false;
        }
    }
    diagnostics.finish();
}

impl StderrTask {
    async fn finish(mut self, deadline: Duration) {
        if timeout(deadline, &mut self.0).await.is_err() {
            self.0.abort();
            let _ = (&mut self.0).await;
        }
    }
}

impl Drop for StderrTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn generate_launch_token() -> Result<String, ProviderProcessError> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(hex::encode(bytes))
}

fn validate_handshake(
    handshake: &Handshake,
    target: &ProviderLaunchTarget,
) -> Result<(), ProviderProcessError> {
    if handshake.provider_id != target.published_id || handshake.provider_version != target.version
    {
        return Err(ProviderProcessError::InvalidHandshake);
    }
    Ok(())
}

/// Logs at which stage a launch failed.
fn launch_failed(stage: &'static str) -> impl FnOnce(&ProviderProcessError) {
    move |error| tracing::warn!(launch.stage = stage, %error, "provider launch failed")
}

async fn force_stop(child: &mut Child, deadline: Duration) -> Result<(), ProviderProcessError> {
    timeout(deadline, child.kill())
        .await
        .map_err(|_| ProviderProcessError::ShutdownTimeout)??;
    Ok(())
}

#[cfg(test)]
mod tests;
