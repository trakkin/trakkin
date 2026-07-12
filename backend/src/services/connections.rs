use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use tokio::sync::Mutex;
use trakkin_provider_sdk::ConfigurationField;
use uuid::Uuid;

use crate::{
    adapters::provider::{ProviderClient, ProviderProcess},
    error::Error,
    models::catalog::{Item, Source},
    services::providers::Providers,
    storage::connections::{ConnectionSummary, CreateConnection, PostgresConnectionRepository},
};

pub struct ConnectionService {
    repository: PostgresConnectionRepository,
    providers: Providers,
    processes: Mutex<HashMap<Uuid, Arc<Mutex<Option<ProviderProcess>>>>>,
}

pub struct NewConnection {
    pub provider_id: String,
    pub display_name: String,
    pub settings: BTreeMap<String, String>,
}

impl ConnectionService {
    pub fn new(repository: PostgresConnectionRepository, providers: Providers) -> Self {
        Self {
            repository,
            providers,
            processes: Mutex::default(),
        }
    }

    pub fn providers(&self) -> Result<Vec<String>, Error> {
        Ok(self.providers.list()?)
    }

    pub async fn describe(&self, provider_id: &str) -> Result<Vec<ConfigurationField>, Error> {
        let process = self.start(provider_id).await?;
        Ok(process.client().describe().await?)
    }

    pub async fn list(&self) -> Result<Vec<ConnectionSummary>, Error> {
        Ok(self.repository.list_connections().await?)
    }

    pub async fn create(&self, connection: NewConnection) -> Result<ConnectionSummary, Error> {
        let display_name = connection.display_name.trim().to_owned();
        if display_name.is_empty() {
            return Err(Error::InvalidRequest("the connection needs a name"));
        }
        let process = self.start(&connection.provider_id).await?;
        let fields = process.client().describe().await?;
        process.client().open(&connection.settings).await?;
        let sources = sources(process.client()).await?;

        let (secrets, settings) = connection
            .settings
            .into_iter()
            .partition(|(key, _)| fields.iter().any(|field| field.secret && field.key == *key));
        let summary = self
            .repository
            .create_connection(CreateConnection {
                provider_id: connection.provider_id,
                display_name,
                settings,
                secrets,
            })
            .await?;
        self.repository.record_sources(summary.id, &sources).await?;
        self.processes
            .lock()
            .await
            .insert(summary.id, Arc::new(Mutex::new(Some(process))));
        Ok(summary)
    }

    pub async fn delete(&self, id: Uuid) -> Result<(), Error> {
        self.repository.delete_connection(id).await?;
        self.processes.lock().await.remove(&id);
        Ok(())
    }

    pub async fn sources(&self, id: Uuid) -> Result<Vec<Source>, Error> {
        Ok(self.repository.list_sources(id).await?)
    }

    pub async fn discover(&self, id: Uuid) -> Result<Vec<Source>, Error> {
        let sources = sources(self.client(id).await?).await?;
        self.repository.record_sources(id, &sources).await?;
        self.sources(id).await
    }

    pub async fn items(
        &self,
        id: Uuid,
        source: String,
        cursor: Option<String>,
    ) -> Result<(Vec<Item>, Option<String>), Error> {
        Ok(self.client(id).await?.items(source, cursor).await?)
    }

    pub async fn lookup(
        &self,
        id: Uuid,
        source: String,
        references: Vec<String>,
    ) -> Result<Vec<Item>, Error> {
        Ok(self.client(id).await?.lookup(source, references).await?)
    }

    pub async fn complete_item(&self, id: Uuid, source: String, key: String) -> Result<(), Error> {
        Ok(self.client(id).await?.complete_item(source, key).await?)
    }

    async fn client(&self, id: Uuid) -> Result<ProviderClient, Error> {
        let stored = self.repository.load_connection(id).await?;
        let process = Arc::clone(self.processes.lock().await.entry(id).or_default());
        let mut process = process.lock().await;
        if let Some(process) = process.as_mut()
            && process.is_running()
        {
            return Ok(process.client());
        }
        let started = self.start(&stored.provider_id).await?;
        started.client().open(&stored.settings).await?;
        Ok(process.insert(started).client())
    }

    async fn start(&self, provider_id: &str) -> Result<ProviderProcess, Error> {
        let executable = self.providers.executable(provider_id)?;
        Ok(ProviderProcess::start(&executable).await?)
    }
}

async fn sources(mut client: ProviderClient) -> Result<Vec<(String, String)>, Error> {
    let sources = client.sources().await?;
    Ok(sources
        .into_iter()
        .map(|source| (source.key, source.display_name))
        .collect())
}
