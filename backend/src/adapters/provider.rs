use std::{collections::BTreeMap, io, path::Path, process::Stdio, time::Duration};

use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    time::timeout,
};
use tonic::transport::Endpoint;
use trakkin_provider_sdk::{
    ClientError, ConfigurationField, ConfigurationValue, Launch, LaunchToken, Source, control,
    library::{self, content_address::Location},
};

use crate::models::catalog::{ContentAddress, Item};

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

impl From<Location> for ContentAddress {
    fn from(location: Location) -> Self {
        match location {
            Location::Reference(reference) => Self::Reference { reference },
            Location::Selection(selection) => Self::Selection { selection },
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
            completed: item.completed,
        }
    }
}

impl ProviderProcess {
    pub(crate) async fn start(executable: &Path) -> io::Result<Self> {
        let mut secret = [0; 32];
        getrandom::fill(&mut secret)?;
        let launch = Launch {
            token: hex::encode(secret),
        };
        let token = LaunchToken::new(&launch.token).map_err(io::Error::other)?;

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

    pub(crate) async fn complete_item(
        &mut self,
        source: String,
        key: String,
    ) -> Result<(), ClientError> {
        self.library.complete_item(source, key).await
    }
}

async fn exchange(child: &mut Child, launch: &Launch) -> io::Result<String> {
    let (Some(input), Some(output)) = (&mut child.stdin, &mut child.stdout) else {
        return Err(io::ErrorKind::BrokenPipe.into());
    };
    let mut line = serde_json::to_vec(launch)?;
    line.push(b'\n');
    input.write_all(&line).await?;

    let mut address = String::new();
    if BufReader::new(output).read_line(&mut address).await? == 0 {
        return Err(io::Error::other("it stopped before it was ready"));
    }
    Ok(address.trim_end().to_owned())
}
