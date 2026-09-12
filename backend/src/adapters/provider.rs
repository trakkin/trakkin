use std::{collections::BTreeMap, io, net::SocketAddr, path::Path, process::Stdio, time::Duration};

use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    time::timeout,
};
use tonic::transport::Endpoint;
use trakkin_provider_sdk::{
    BOOTSTRAP_VERSION, ClientError, ConfigurationField, ConfigurationValue, Failure, FailureKind,
    LaunchRequest, LaunchToken, MAXIMUM_BOOTSTRAP_MESSAGE_BYTES, Source, control,
    library::{self, content_address::Location, field, value, write_result::Outcome},
    parse_ready_message,
    wire::trakkin::common::v1 as wire,
};
use uuid::Uuid;

use crate::{
    error::{
        ApplicationError, ApplicationErrorCode, ApplicationFieldProblem, ApplicationRetryAdvice,
        ApplicationRetryAfter,
    },
    models::{
        catalog::{
            ContentAddress, Extent, Field, FieldValue, Item, ItemValue, ProgressCounter, State,
        },
        sync::{Change, WriteOutcome},
    },
};

const START_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) struct ProviderProcess {
    child: Child,
    client: ProviderClient,
}

#[derive(Clone)]
pub(crate) struct ProviderClient {
    control: control::Client,
    library: library::Client,
}

impl From<ClientError> for ApplicationError {
    fn from(error: ClientError) -> Self {
        let failure = match error {
            ClientError::Provider(failure) => failure,
            ClientError::Transport(status) => {
                tracing::warn!(%status, "provider call failed");
                return Self::new(
                    ApplicationErrorCode::ProviderUnavailable,
                    "The provider did not respond. Try again.",
                );
            }
        };
        let code = match failure.kind {
            FailureKind::InvalidInput => ApplicationErrorCode::ProviderInvalidInput,
            FailureKind::Authentication => ApplicationErrorCode::ProviderAuthenticationFailed,
            FailureKind::Permission => ApplicationErrorCode::ProviderAuthorizationFailed,
            FailureKind::RateLimited => ApplicationErrorCode::ProviderRateLimited,
            FailureKind::Unavailable => ApplicationErrorCode::ProviderUnavailable,
            FailureKind::Conflict => ApplicationErrorCode::ProviderConflict,
            FailureKind::Unsupported => ApplicationErrorCode::ProviderUnsupported,
            FailureKind::InvalidData => ApplicationErrorCode::InvalidProviderData,
            FailureKind::Internal | FailureKind::Unspecified => {
                ApplicationErrorCode::ProviderInternal
            }
        };
        let after = failure.retry.delay().map(|delay| ApplicationRetryAfter {
            seconds: delay.as_secs() as i64,
            nanoseconds: delay.subsec_nanos() as i32,
        });
        Self::provider(
            code,
            failure.message,
            failure.code,
            failure
                .field_problems
                .into_iter()
                .map(|problem| ApplicationFieldProblem {
                    path: problem.path,
                    code: problem.code,
                    message: problem.message,
                })
                .collect(),
            ApplicationRetryAdvice {
                retryable: failure.retry.is_retryable(),
                after,
            },
        )
    }
}

impl From<Location> for ContentAddress {
    fn from(location: Location) -> Self {
        match location {
            Location::Reference(reference) => Self::Reference { reference },
            Location::Selection(selection) => Self::Selection { selection },
            Location::Counter(counter) => Self::Counter(ProgressCounter {
                reference: counter.reference,
                axis: counter.axis,
            }),
        }
    }
}

impl From<trakkin_provider_sdk::Item> for Item {
    fn from(item: trakkin_provider_sdk::Item) -> Self {
        Self {
            key: item.key,
            parent: item.parent,
            title: item.title,
            order: item.order,
            addresses: item
                .addresses
                .into_iter()
                .filter_map(|address| address.location)
                .map(ContentAddress::from)
                .collect(),
            extents: item
                .extents
                .into_iter()
                .map(|extent| Extent {
                    axis: extent.axis,
                    count: extent.count,
                })
                .collect(),
            state: item.state.map(|state| State {
                fields: state.fields.into_iter().filter_map(field_value).collect(),
                revision: state.revision,
            }),
        }
    }
}

impl From<FieldValue> for library::FieldValue {
    fn from(value: FieldValue) -> Self {
        let field = match value.field {
            Field::Completed => field::Kind::Completed(()),
            Field::Progress { axis } => field::Kind::Progress(axis),
        };
        let value = match value.value {
            ItemValue::Flag(flag) => value::Kind::Flag(flag),
            ItemValue::Count(count) => value::Kind::Count(count),
        };
        Self {
            field: Some(library::Field { kind: Some(field) }),
            value: Some(library::Value { kind: Some(value) }),
        }
    }
}

impl ProviderProcess {
    pub(crate) async fn start(executable: &Path) -> io::Result<Self> {
        let mut secret = [0; 32];
        getrandom::fill(&mut secret)?;
        let launch = LaunchRequest {
            bootstrap_version: BOOTSTRAP_VERSION,
            process_instance_id: Uuid::new_v4().to_string(),
            bind_address: "127.0.0.1:0".to_owned(),
            launch_token: hex::encode(secret),
        };
        let token = LaunchToken::new(&launch.launch_token).map_err(io::Error::other)?;

        let mut child = Command::new(executable)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let address = timeout(START_TIMEOUT, exchange(&mut child, &launch)).await??;
        let channel = Endpoint::from_shared(format!("http://{address}"))
            .map_err(io::Error::other)?
            .connect()
            .await
            .map_err(io::Error::other)?;
        Ok(Self {
            child,
            client: ProviderClient {
                control: control::Client::new(channel.clone(), token.clone(), REQUEST_TIMEOUT),
                library: library::Client::new(channel, token, REQUEST_TIMEOUT),
            },
        })
    }

    pub(crate) fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub(crate) fn client(&self) -> ProviderClient {
        self.client.clone()
    }
}

impl ProviderClient {
    pub(crate) async fn describe(&mut self) -> Result<Vec<ConfigurationField>, ClientError> {
        self.control.describe_connection().await
    }

    pub(crate) async fn open(
        &mut self,
        settings: &BTreeMap<String, String>,
    ) -> Result<(), ClientError> {
        let settings = settings.iter().map(|(key, value)| ConfigurationValue {
            key: key.clone(),
            value: value.clone(),
        });
        self.control.open_connection(settings.collect()).await
    }

    pub(crate) async fn sources(&mut self) -> Result<Vec<Source>, ClientError> {
        self.control.discover_sources().await
    }

    pub(crate) async fn items(
        &mut self,
        source: String,
        cursor: Option<String>,
    ) -> Result<(Vec<Item>, Option<String>), ClientError> {
        let page = self.library.list_items(source, cursor).await?;
        Ok((
            page.items.into_iter().map(Item::from).collect(),
            page.cursor,
        ))
    }

    pub(crate) async fn lookup(
        &mut self,
        source: String,
        references: Vec<String>,
    ) -> Result<Vec<Item>, ClientError> {
        let items = self.library.lookup(source, references).await?;
        Ok(items.into_iter().map(Item::from).collect())
    }

    pub(crate) async fn write(
        &mut self,
        source: String,
        change: &Change,
    ) -> Result<WriteOutcome, ApplicationError> {
        let write = library::Write {
            item: change.destination.key.clone(),
            fields: change.fields.iter().cloned().map(Into::into).collect(),
            expected_revision: change.destination.revision().map(str::to_owned),
        };
        let result = self.library.write(source, write).await?;
        match result.outcome {
            Some(Outcome::Applied(item)) => Ok(WriteOutcome::Applied(item.into())),
            Some(Outcome::Unchanged(item)) => Ok(WriteOutcome::Unchanged(item.into())),
            Some(Outcome::Conflicted(item)) => Ok(WriteOutcome::Conflicted(item.into())),
            Some(Outcome::Rejected(failure)) => {
                Err(ClientError::Provider(received(failure)?).into())
            }
            Some(Outcome::Uncertain(failure)) => Err(ApplicationError::new(
                ApplicationErrorCode::ProviderUnavailable,
                format!("nothing confirms the write: {}", received(failure)?),
            )),
            None => Err(ApplicationError::new(
                ApplicationErrorCode::InvalidProviderData,
                "the write has no result",
            )),
        }
    }
}

fn received(failure: wire::Failure) -> Result<Failure, ClientError> {
    failure.try_into().map_err(ClientError::Provider)
}

// Fields that this version doesn't know are left out.
fn field_value(value: library::FieldValue) -> Option<FieldValue> {
    let field = match value.field?.kind? {
        field::Kind::Completed(()) => Field::Completed,
        field::Kind::Progress(axis) => Field::Progress { axis },
    };
    let value = match value.value?.kind? {
        value::Kind::Flag(flag) => ItemValue::Flag(flag),
        value::Kind::Count(count) => ItemValue::Count(count),
    };
    Some(FieldValue { field, value })
}

async fn exchange(child: &mut Child, launch: &LaunchRequest) -> io::Result<SocketAddr> {
    let (Some(input), Some(output)) = (&mut child.stdin, &mut child.stdout) else {
        return Err(io::ErrorKind::BrokenPipe.into());
    };
    let mut line = serde_json::to_vec(launch)?;
    line.push(b'\n');
    input.write_all(&line).await?;

    let mut ready = String::new();
    let mut output = BufReader::new(output).take(MAXIMUM_BOOTSTRAP_MESSAGE_BYTES + 1);
    if output.read_line(&mut ready).await? == 0 {
        return Err(io::Error::other("it stopped before it was ready"));
    }
    let (_, address) = parse_ready_message(ready.as_bytes(), launch).map_err(io::Error::other)?;
    Ok(address)
}
