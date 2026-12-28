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
        Client as ControlClient, ClientError, MAXIMUM_CONCURRENT_IMAGE_READS, Session,
        model::{Handshake, Image, ReadImageRequest},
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
pub(super) struct ProviderImageClient {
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
    image_permits: std::sync::Arc<tokio::sync::Semaphore>,
}

struct ProviderStderrTask(JoinHandle<()>);

impl ProviderImageClient {
    #[cfg(test)]
    pub(super) async fn read_image(
        &mut self,
        request: ReadImageRequest,
    ) -> Result<Image, ClientError> {
        let permit = self.reserve().await?;
        self.read_reserved(&permit, request).await
    }

    pub(super) async fn reserve(&self) -> Result<tokio::sync::OwnedSemaphorePermit, ClientError> {
        timeout(Duration::from_secs(5), self.permits.clone().acquire_owned())
            .await
            .map_err(|_| {
                ClientError::Transport(tonic::Status::deadline_exceeded(
                    "image admission timed out",
                ))
            })
            .map(|permit| permit.expect("image semaphore is never closed"))
    }

    pub(super) async fn read_reserved(
        &mut self,
        _permit: &tokio::sync::OwnedSemaphorePermit,
        request: ReadImageRequest,
    ) -> Result<Image, ClientError> {
        self.client.read_image(request).await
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
            image_permits: std::sync::Arc::new(tokio::sync::Semaphore::new(
                MAXIMUM_CONCURRENT_IMAGE_READS,
            )),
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

    pub(super) fn identity(&self) -> &AdapterIdentity {
        &self.identity
    }

    pub(super) fn image_client(&self) -> ProviderImageClient {
        ProviderImageClient {
            client: self.control.clone(),
            permits: std::sync::Arc::clone(&self.image_permits),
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
mod tests;
