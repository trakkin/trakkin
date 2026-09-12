use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use tokio::sync::Mutex;
use trakkin_provider_sdk::ConfigurationField;
use uuid::Uuid;

use crate::{
    adapters::provider::{ProviderClient, ProviderProcess},
    error::{ApplicationError, ApplicationErrorCode},
    models::{
        catalog::{Item, Source},
        sync::{Change, WriteOutcome},
    },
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

pub struct ConnectionConfiguration {
    pub fields: Vec<ConfigurationField>,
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

    pub fn providers(&self) -> Result<Vec<String>, ApplicationError> {
        Ok(self.providers.list()?)
    }

    pub async fn describe(
        &self,
        provider_id: &str,
    ) -> Result<Vec<ConfigurationField>, ApplicationError> {
        let process = self.start(provider_id).await?;
        Ok(process.client().describe().await?)
    }

    pub async fn list(&self) -> Result<Vec<ConnectionSummary>, ApplicationError> {
        Ok(self.repository.list_connections().await?)
    }

    pub async fn create(
        &self,
        connection: NewConnection,
    ) -> Result<ConnectionSummary, ApplicationError> {
        let display_name = valid_name(&connection.display_name)?;
        let process = self.start(&connection.provider_id).await?;
        let fields = process.client().describe().await?;
        process.client().open(&connection.settings).await?;
        let sources = sources(process.client()).await?;

        let (secrets, settings) = split_secrets(connection.settings, &fields);
        let summary = self
            .repository
            .create_connection(CreateConnection {
                provider_id: connection.provider_id,
                display_name: display_name.to_owned(),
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

    pub async fn rename(
        &self,
        id: Uuid,
        display_name: &str,
    ) -> Result<ConnectionSummary, ApplicationError> {
        let display_name = valid_name(display_name)?;
        Ok(self.repository.rename_connection(id, display_name).await?)
    }

    pub async fn configuration(
        &self,
        id: Uuid,
    ) -> Result<ConnectionConfiguration, ApplicationError> {
        let stored = self.repository.load_connection(id).await?;
        Ok(ConnectionConfiguration {
            fields: self.describe(&stored.provider_id).await?,
            settings: stored.settings,
        })
    }

    // Secrets are never sent to the browser, so one that is missing from the request keeps its value.
    pub async fn reconfigure(
        &self,
        id: Uuid,
        mut settings: BTreeMap<String, String>,
    ) -> Result<(), ApplicationError> {
        let stored = self.repository.load_connection(id).await?;
        for (key, value) in stored.secrets {
            settings.entry(key).or_insert(value);
        }
        let process = self.start(&stored.provider_id).await?;
        let fields = process.client().describe().await?;
        process.client().open(&settings).await?;
        let sources = sources(process.client()).await?;

        let (secrets, settings) = split_secrets(settings, &fields);
        self.repository
            .replace_settings(id, settings, secrets)
            .await?;
        self.repository.record_sources(id, &sources).await?;
        self.processes
            .lock()
            .await
            .insert(id, Arc::new(Mutex::new(Some(process))));
        Ok(())
    }

    pub async fn delete(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.repository.delete_connection(id).await?;
        self.processes.lock().await.remove(&id);
        Ok(())
    }

    pub async fn sources(&self, id: Uuid) -> Result<Vec<Source>, ApplicationError> {
        Ok(self.repository.list_sources(id).await?)
    }

    pub async fn discover(&self, id: Uuid) -> Result<Vec<Source>, ApplicationError> {
        let sources = sources(self.client(id).await?).await?;
        self.repository.record_sources(id, &sources).await?;
        self.sources(id).await
    }

    pub async fn items(
        &self,
        id: Uuid,
        source: String,
        cursor: Option<String>,
    ) -> Result<(Vec<Item>, Option<String>), ApplicationError> {
        Ok(self.client(id).await?.items(source, cursor).await?)
    }

    pub async fn lookup(
        &self,
        id: Uuid,
        source: String,
        references: Vec<String>,
    ) -> Result<Vec<Item>, ApplicationError> {
        Ok(self.client(id).await?.lookup(source, references).await?)
    }

    pub async fn write(
        &self,
        id: Uuid,
        source: String,
        change: &Change,
    ) -> Result<WriteOutcome, ApplicationError> {
        self.client(id).await?.write(source, change).await
    }

    async fn client(&self, id: Uuid) -> Result<ProviderClient, ApplicationError> {
        let stored = self.repository.load_connection(id).await?;
        let process = Arc::clone(self.processes.lock().await.entry(id).or_default());
        let mut process = process.lock().await;
        if let Some(process) = process.as_mut()
            && process.is_running()
        {
            return Ok(process.client());
        }
        let started = self.start(&stored.provider_id).await?;
        let settings = stored.settings.into_iter().chain(stored.secrets).collect();
        started.client().open(&settings).await?;
        Ok(process.insert(started).client())
    }

    async fn start(&self, provider_id: &str) -> Result<ProviderProcess, ApplicationError> {
        let executable = self.providers.executable(provider_id)?;
        Ok(ProviderProcess::start(&executable).await?)
    }
}

fn valid_name(name: &str) -> Result<&str, ApplicationError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "the connection needs a name",
        ));
    }
    Ok(name)
}

fn split_secrets(
    settings: BTreeMap<String, String>,
    fields: &[ConfigurationField],
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    settings
        .into_iter()
        .partition(|(key, _)| fields.iter().any(|field| field.secret && field.key == *key))
}

async fn sources(mut client: ProviderClient) -> Result<Vec<(String, String)>, ApplicationError> {
    let sources = client.sources().await?;
    Ok(sources
        .into_iter()
        .map(|source| (source.key, source.display_name))
        .collect())
}
