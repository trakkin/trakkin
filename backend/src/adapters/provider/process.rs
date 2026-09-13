use std::{path::Path, process::Stdio, time::Duration};

use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    time::timeout,
};
use tonic::transport::Endpoint;
use trakkin_provider_sdk::{
    BOOTSTRAP_VERSION, LaunchRequest, LaunchToken, MAXIMUM_BOOTSTRAP_MESSAGE_BYTES,
    control::Client as ControlClient, library::Client as LibraryClient, parse_ready_message,
};

use super::AdapterProcessError;
use crate::adapters::contract::LaunchAdapter;

const READY_TIMEOUT: Duration = Duration::from_secs(5);
const RPC_TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct ProviderProcess {
    child: Child,
    control: ControlClient,
    library: LibraryClient,
}

impl ProviderProcess {
    pub(super) async fn launch(
        command: LaunchAdapter,
        executable: &Path,
    ) -> Result<Self, AdapterProcessError> {
        validate_process_instance_id(&command.process_instance_id)?;
        let launch = LaunchRequest {
            bootstrap_version: BOOTSTRAP_VERSION,
            process_instance_id: command.process_instance_id,
            bind_address: "127.0.0.1:0".to_owned(),
            launch_token: generate_launch_token()?,
        };
        let mut child = spawn_child(executable)?;
        let (control, library) = match initialize_child(&mut child, &launch).await {
            Ok(initialized) => initialized,
            Err(error) => {
                let _ = force_stop(&mut child, SHUTDOWN_TIMEOUT)
                    .await
                    .inspect_err(|error| {
                        tracing::warn!(%error, "provider cleanup after launch failure failed");
                    });
                return Err(error);
            }
        };
        Ok(Self {
            child,
            control,
            library,
        })
    }

    pub(super) fn client(&mut self) -> &mut ControlClient {
        &mut self.control
    }

    pub(super) fn control_client(&self) -> ControlClient {
        self.control.clone()
    }

    pub(super) fn library_client(&self) -> LibraryClient {
        self.library.clone()
    }

    pub(super) async fn retire(mut self) -> Result<(), AdapterProcessError> {
        force_stop(&mut self.child, SHUTDOWN_TIMEOUT).await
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
) -> Result<(ControlClient, LibraryClient), AdapterProcessError> {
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
    let channel = timeout(
        RPC_TIMEOUT,
        Endpoint::new(format!("http://{address}"))?.connect(),
    )
    .await
    .map_err(|_| AdapterProcessError::RpcTimeout("connect"))??;
    let token = LaunchToken::new(&launch.launch_token)
        .map_err(|_| AdapterProcessError::InvalidLaunchToken)?;
    let control = ControlClient::new(channel.clone(), token.clone(), RPC_TIMEOUT)
        .map_err(|_| AdapterProcessError::InvalidControlConfiguration)?;
    let library = LibraryClient::new(channel, token, RPC_TIMEOUT)
        .with_budgets(Duration::from_secs(20), Duration::from_secs(30));
    Ok((control, library))
}

fn spawn_child(executable: &Path) -> Result<Child, AdapterProcessError> {
    Ok(Command::new(executable)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?)
}

fn generate_launch_token() -> Result<String, AdapterProcessError> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(hex::encode(bytes))
}

async fn force_stop(child: &mut Child, deadline: Duration) -> Result<(), AdapterProcessError> {
    timeout(deadline, child.kill())
        .await
        .map_err(|_| AdapterProcessError::ShutdownTimeout)??;
    Ok(())
}

#[cfg(test)]
mod tests {
    use tonic::transport::Channel;

    use super::*;

    #[tokio::test]
    #[cfg(unix)]
    async fn forced_retirement_kills_and_reaps_the_direct_child() {
        let mut child = Command::new("/bin/sh")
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
    async fn typed_control_calls_preserve_deadlines() {
        use axum::{Router, routing::post};

        let router = Router::new().route(
            "/trakkin.control.v1.ControlService/DescribeConnection",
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
        let error = AdapterProcessError::control(
            "DescribeConnection",
            control.describe_connection().await.unwrap_err(),
        );
        assert!(
            matches!(error, AdapterProcessError::RpcTimeout("DescribeConnection")),
            "{error:?}"
        );
        server.abort();
    }
}
