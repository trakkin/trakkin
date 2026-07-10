use std::{collections::BTreeMap, io, path::Path};

use serde::Deserialize;
use tokio::sync::Mutex;
use trakkin_provider_sdk::{Item, Source};

use crate::{
    error::Error,
    files,
    provider::{ProviderClient, ProviderProcess},
};

pub struct Connections(BTreeMap<String, Connection>);

pub struct Connection {
    configuration: Configuration,
    process: Mutex<Option<ProviderProcess>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Configuration {
    name: String,
    command: String,
    #[serde(default)]
    settings: BTreeMap<String, String>,
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("connections.toml could not be read: {0}")]
    Read(#[from] io::Error),
    #[error("connections.toml is invalid: {0}")]
    Parse(#[from] toml::de::Error),
}

impl Connections {
    pub fn load(data_directory: &Path) -> Result<Self, LoadError> {
        let text = files::read_or_empty(&data_directory.join("connections.toml"))?;
        let configurations: BTreeMap<String, Configuration> = toml::from_str(&text)?;
        let connections = configurations.into_iter().map(|(id, configuration)| {
            let connection = Connection {
                configuration,
                process: Mutex::default(),
            };
            (id, connection)
        });
        Ok(Self(connections.collect()))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Connection)> {
        self.0.iter()
    }

    pub fn get(&self, id: &str) -> Result<&Connection, Error> {
        self.0
            .get(id)
            .ok_or_else(|| Error::ConnectionNotFound(id.to_owned()))
    }
}

impl Connection {
    pub fn name(&self) -> &str {
        &self.configuration.name
    }

    pub async fn sources(&self) -> Result<Vec<Source>, Error> {
        self.provider().await?.sources().await
    }

    pub async fn items(&self, source: String) -> Result<Vec<Item>, Error> {
        self.provider().await?.items(source).await
    }

    pub async fn lookup(
        &self,
        source: String,
        references: Vec<String>,
    ) -> Result<Vec<Item>, Error> {
        self.provider().await?.lookup(source, references).await
    }

    pub async fn complete_item(&self, source: String, key: String) -> Result<(), Error> {
        self.provider().await?.complete_item(source, key).await
    }

    async fn provider(&self) -> Result<ProviderClient, Error> {
        let mut process = self.process.lock().await;
        if let Some(process) = process.as_mut()
            && process.is_running()
        {
            return Ok(process.client());
        }
        let started = ProviderProcess::start(&self.configuration.command).await?;
        started.client().open(&self.configuration.settings).await?;
        Ok(process.insert(started).client())
    }
}
