use std::{collections::BTreeMap, io, path::Path, process::Stdio, time::Duration};

use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    time::timeout,
};
use tonic::{
    Request,
    transport::{Channel, Endpoint},
};
use trakkin_provider_sdk::{
    ConfigurationField, ConfigurationValue, Launch, LaunchToken, Source,
    control::{ControlServiceClient, DescribeConnectionRequest, OpenConnectionRequest},
    library::{
        CompleteItemRequest, LibraryServiceClient, ListItemsRequest, ListSourcesRequest,
        LookupRequest,
    },
};

use crate::{error::Error, models::catalog::Item};

const START_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) struct ProviderProcess {
    child: Child,
    client: ProviderClient,
}

#[derive(Clone)]
pub(crate) struct ProviderClient {
    control: ControlServiceClient<Channel>,
    library: LibraryServiceClient<Channel>,
    token: LaunchToken,
}

impl From<trakkin_provider_sdk::Item> for Item {
    fn from(item: trakkin_provider_sdk::Item) -> Self {
        Self {
            key: item.key,
            title: item.title,
            references: item.references,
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
                control: ControlServiceClient::new(channel.clone()),
                library: LibraryServiceClient::new(channel),
                token,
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
    pub(crate) async fn describe(&mut self) -> Result<Vec<ConfigurationField>, Error> {
        let request = self.request(DescribeConnectionRequest {});
        Ok(self
            .control
            .describe_connection(request)
            .await?
            .into_inner()
            .fields)
    }

    pub(crate) async fn open(&mut self, settings: &BTreeMap<String, String>) -> Result<(), Error> {
        let settings = settings.iter().map(|(key, value)| ConfigurationValue {
            key: key.clone(),
            value: value.clone(),
        });
        let request = self.request(OpenConnectionRequest {
            settings: settings.collect(),
        });
        self.control.open_connection(request).await?;
        Ok(())
    }

    pub(crate) async fn sources(&mut self) -> Result<Vec<Source>, Error> {
        let request = self.request(ListSourcesRequest {});
        Ok(self
            .library
            .list_sources(request)
            .await?
            .into_inner()
            .sources)
    }

    pub(crate) async fn items(&mut self, source: String) -> Result<Vec<Item>, Error> {
        let request = self.request(ListItemsRequest { source });
        let mut responses = self.library.list_items(request).await?.into_inner();
        let mut items = Vec::new();
        while let Some(response) = responses.message().await? {
            items.extend(response.item.map(Item::from));
        }
        Ok(items)
    }

    pub(crate) async fn lookup(
        &mut self,
        source: String,
        references: Vec<String>,
    ) -> Result<Vec<Item>, Error> {
        let request = self.request(LookupRequest { source, references });
        let items = self.library.lookup(request).await?.into_inner().items;
        Ok(items.into_iter().map(Item::from).collect())
    }

    pub(crate) async fn complete_item(&mut self, source: String, key: String) -> Result<(), Error> {
        let request = self.request(CompleteItemRequest { source, key });
        self.library.complete_item(request).await?;
        Ok(())
    }

    fn request<T>(&self, message: T) -> Request<T> {
        let mut request = Request::new(message);
        self.token.apply(&mut request);
        request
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
