use std::{ffi::OsStr, process::Stdio, time::Duration};

use serde::Deserialize;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    time::timeout,
};
use tonic::{Code, Request, transport::Channel};

use crate::{
    BOOTSTRAP_VERSION, ClientError, LaunchRequest, LaunchToken, MAX_BOOTSTRAP_MESSAGE_BYTES,
    PROTOCOL_VERSION, Version,
    codec::Wire,
    common::Key,
    control::{self, Handshake, Health, Secrets},
    library::{self, library_service_client::LibraryServiceClient, list_items_response::Outcome},
    parse_ready_message,
    wire::trakkin::control::v1::{HandshakeRequest, control_service_client::ControlServiceClient},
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
        timeout(TIMEOUT, Self::start(command, expected_id)).await?
    }

    async fn start(command: &mut Command, expected_id: &str) -> Result<Self> {
        let mut child = command
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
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
        child.stdin.take().unwrap().write_all(&message).await?;
        let mut line = Vec::new();
        BufReader::new(child.stdout.take().unwrap())
            .take(MAX_BOOTSTRAP_MESSAGE_BYTES + 1)
            .read_until(b'\n', &mut line)
            .await?;
        let (_, address) = parse_ready_message(&line, &launch)?;
        let channel = Channel::from_shared(format!("http://{address}"))?
            .connect()
            .await?;
        let token = LaunchToken::new(&launch.launch_token)?;
        let mut raw = ControlServiceClient::new(channel.clone());
        let mut hello = HandshakeRequest {
            process_instance_id: launch.process_instance_id.clone(),
            protocol_version: PROTOCOL_VERSION.to_string(),
        };
        if !matches!(raw.handshake(hello.clone()).await, Err(status) if status.code() == Code::Unauthenticated)
        {
            return Err("handshake without a launch token was not rejected".into());
        }
        hello.protocol_version = Version::new(PROTOCOL_VERSION.major + 1, 0, 0).to_string();
        let mut request = Request::new(hello);
        token.apply(&mut request);
        if !matches!(raw.handshake(request).await, Err(status) if status.code() == Code::FailedPrecondition)
        {
            return Err("an incompatible protocol was not rejected".into());
        }
        let mut control = control::Client::new(channel.clone(), token.clone(), TIMEOUT)?;
        let handshake = control.handshake(&launch.process_instance_id).await?;
        if handshake.provider_id != expected_id {
            return Err("unexpected provider identity".into());
        }
        let session = control.session().await?;
        if control.health().await? != Health::Ready {
            return Err("provider is not ready".into());
        }
        control.describe_connection().await?;
        control.list_authentication_methods().await?;
        check_page_bounds(channel.clone(), &token).await?;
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
        self.control.shutdown(None).await?;
        if !timeout(TIMEOUT, self.child.wait()).await??.success() {
            return Err("provider exited unsuccessfully".into());
        }
        Ok(())
    }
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
            return Err("invalid page limit was not rejected".into());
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
        return Err("unexpected provider version".into());
    }
    provider
        .session
        .changed(Secrets {
            revision: 1,
            values: Vec::new(),
        })
        .await?;
    let library = Key::new("fixture", "unopened");
    match provider.library.describe(library.clone(), "describe").await {
        Ok(_) | Err(ClientError::Provider(_)) => {}
        Err(error) => return Err(error.into()),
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
    match provider.library.write(library, "write", vec![write]).await {
        Err(ClientError::Provider(_)) => {}
        Ok(writes)
            if matches!(
                writes.results.as_slice(),
                [library::WriteResult {
                    outcome: Some(library::write_result::Outcome::Rejected(_)),
                    ..
                }]
            ) => {}
        _ => return Err("write to an unopened connection was not rejected".into()),
    }
    provider.shutdown().await
}
