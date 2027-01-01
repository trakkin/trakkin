use std::{ffi::OsStr, fmt::Display, future::Future, process::Stdio, time::Duration};

use serde::Deserialize;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    time::timeout,
};
use tonic::{Code, Request, Status, transport::Channel};

use crate::{
    BOOTSTRAP_VERSION, ClientError, LaunchRequest, LaunchToken, MAX_BOOTSTRAP_MESSAGE_BYTES,
    PROTOCOL_VERSION, Version,
    codec::Wire,
    common::Key,
    control::{self, Handshake, Health, Secrets},
    library::{self, library_service_client::LibraryServiceClient, list_items_response::Outcome},
    parse_ready_message,
    wire::trakkin::control::v1::{
        HandshakeRequest, HealthRequest, HostMessage, control_service_client::ControlServiceClient,
        host_message::Message,
    },
};

const TIMEOUT: Duration = Duration::from_secs(10);

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub struct Provider {
    child: Child,
    pub handshake: Handshake,
    pub control: control::Client,
    pub library: library::Client,
    pub session: control::Session,
}

#[derive(Deserialize)]
struct Manifest {
    id: String,
    version: String,
}

impl Provider {
    pub async fn launch(command: &mut Command, expected_id: &str) -> Result<Self> {
        let mut child = command
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("Could not start provider: {error}"))?;
        let mut token = [0; 32];
        getrandom::fill(&mut token)?;
        let launch = LaunchRequest {
            bootstrap_version: BOOTSTRAP_VERSION,
            process_instance_id: "local-conformance".into(),
            bind_address: "127.0.0.1:0".into(),
            launch_token: hex::encode(token),
        };
        let mut message = serde_json::to_vec(&launch)?;
        message.push(b'\n');
        step(
            "Send launch request",
            child.stdin.take().unwrap().write_all(&message),
        )
        .await?;
        let mut line = Vec::new();
        let mut stdout =
            BufReader::new(child.stdout.take().unwrap()).take(MAX_BOOTSTRAP_MESSAGE_BYTES + 1);
        step(
            "Read ready message from stdout",
            stdout.read_until(b'\n', &mut line),
        )
        .await?;
        let (_, address) = parse_ready_message(&line, &launch)?;
        let channel = step(
            "Connect to provider",
            Channel::from_shared(format!("http://{address}"))?.connect(),
        )
        .await?;
        let token = LaunchToken::new(&launch.launch_token)?;
        let mut raw = ControlServiceClient::new(channel.clone());
        let mut hello = HandshakeRequest {
            process_instance_id: launch.process_instance_id.clone(),
            protocol_version: PROTOCOL_VERSION.to_string(),
        };
        expect_rejection(
            "Health without a launch token",
            Code::Unauthenticated,
            raw.health(HealthRequest {}),
        )
        .await?;
        expect_rejection(
            "Session without a launch token",
            Code::Unauthenticated,
            open_session(&mut raw, hello.clone(), None),
        )
        .await?;
        hello.protocol_version = Version::new(PROTOCOL_VERSION.major + 1, 0, 0).to_string();
        expect_rejection(
            "Session with an incompatible protocol",
            Code::FailedPrecondition,
            open_session(&mut raw, hello, Some(&token)),
        )
        .await?;

        let mut control = control::Client::new(channel.clone(), token.clone(), TIMEOUT)?;
        let (handshake, session) = step(
            "Session handshake",
            control.session(&launch.process_instance_id),
        )
        .await?;
        if handshake.provider_id != expected_id {
            return Err(format!(
                "Expected provider {expected_id}, received {}",
                handshake.provider_id
            )
            .into());
        }
        if step("Health", control.health()).await? != Health::Ready {
            return Err("Provider is not ready".into());
        }
        step("DescribeConnection", control.describe_connection()).await?;
        step(
            "ListAuthenticationMethods",
            control.list_authentication_methods(),
        )
        .await?;
        step(
            "ListItems with invalid page limits",
            check_page_bounds(channel.clone(), &token),
        )
        .await?;
        let library = library::Client::new(channel, token, TIMEOUT);
        Ok(Self {
            child,
            handshake,
            control,
            library,
            session,
        })
    }

    pub async fn shutdown(mut self) -> Result<()> {
        step("Shutdown", self.control.shutdown(None)).await?;
        let status = step("Wait for process exit after Shutdown", self.child.wait()).await?;
        if !status.success() {
            return Err(format!("Provider exited with {status}").into());
        }
        Ok(())
    }
}

async fn step<T, E: Display>(
    name: &str,
    operation: impl Future<Output = std::result::Result<T, E>>,
) -> Result<T> {
    timeout(TIMEOUT, operation)
        .await
        .map_err(|_| format!("{name} timed out after {} seconds", TIMEOUT.as_secs()))?
        .map_err(|error| format!("{name}: {error}").into())
}

async fn expect_rejection<T>(
    name: &str,
    expected: Code,
    call: impl Future<Output = std::result::Result<T, Status>>,
) -> Result<()> {
    step(name, async {
        match call.await {
            Err(status) if status.code() == expected => Ok(()),
            Err(status) => Err(format!("Expected {expected:?}, received {status}")),
            Ok(_) => Err(format!(
                "Expected {expected:?}, but the request was accepted"
            )),
        }
    })
    .await
}

async fn open_session(
    client: &mut ControlServiceClient<Channel>,
    handshake: HandshakeRequest,
    token: Option<&LaunchToken>,
) -> std::result::Result<(), Status> {
    let mut request = Request::new(tokio_stream::once(HostMessage {
        message: Some(Message::Handshake(handshake)),
    }));
    if let Some(token) = token {
        token.apply(&mut request);
    }
    // Some servers send response headers before they reject a streaming call.
    client
        .session(request)
        .await?
        .into_inner()
        .message()
        .await?;
    Ok(())
}

async fn check_page_bounds(channel: Channel, token: &LaunchToken) -> Result<()> {
    let mut raw = LibraryServiceClient::new(channel);
    for limit in [0, library::MAX_PAGE_SIZE + 1] {
        let mut request = Request::new(library::ListItemsRequest {
            library: Some(Key::new("fixture", "unopened")),
            context: Some(library::Context::with_timeout("invalid-page", TIMEOUT)?.into_wire()),
            cursor: None,
            limit,
        });
        token.apply(&mut request);
        let response = raw.list_items(request).await?.into_inner();
        if !matches!(response.outcome, Some(Outcome::Failure(error)) if error.kind == crate::wire::trakkin::common::v1::FailureKind::InvalidInput as i32)
        {
            return Err(format!("Expected INVALID_INPUT for page limit {limit}").into());
        }
    }
    Ok(())
}

/// Checks that a provider is the one its `provider.toml` describes, and how it behaves before an
/// account is connected.
pub async fn check(executable: impl AsRef<OsStr>, manifest: &str) -> Result<()> {
    let manifest: Manifest = toml::from_str(manifest)?;
    let mut provider = Provider::launch(&mut Command::new(executable), &manifest.id).await?;
    if provider.handshake.provider_version != manifest.version {
        return Err(format!(
            "Expected version {}, received {}",
            manifest.version, provider.handshake.provider_version
        )
        .into());
    }
    step(
        "Send credential change",
        provider.session.changed(Secrets {
            revision: 1,
            values: Vec::new(),
        }),
    )
    .await?;
    tokio::select! {
        biased;
        update = provider.session.next_update() => match update? {
            None => return Err("Session closed before Shutdown".into()),
            Some(_) => return Err("Provider changed credentials before sign-in".into()),
        },
        result = check_unopened_library(&mut provider.library) => result?,
    }
    provider.shutdown().await
}

async fn check_unopened_library(client: &mut library::Client) -> Result<()> {
    let library = Key::new("fixture", "unopened");
    match client.describe(library.clone(), "describe").await {
        Ok(_) | Err(ClientError::Provider(_)) => {}
        Err(error) => return Err(format!("Describe: {error}").into()),
    }
    let write = library::Write {
        operation: library::Operation::Update as i32,
        item: "conformance".into(),
        operation_id: vec![0xff, 0],
        fields: vec![library::FieldValue::new(
            library::field::Kind::Completed(()),
            library::value::Kind::Flag(true),
        )],
        ..Default::default()
    };
    match client.write(library, "write", vec![write]).await {
        Err(ClientError::Provider(_)) => {}
        Ok(writes)
            if matches!(
                writes.results.as_slice(),
                [library::WriteResult {
                    outcome: Some(library::write_result::Outcome::Rejected(_)),
                    ..
                }]
            ) => {}
        Err(error) => return Err(format!("Write: {error}").into()),
        Ok(_) => return Err("Provider accepted a write to an unopened connection".into()),
    }
    Ok(())
}
