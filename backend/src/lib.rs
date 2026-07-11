mod adapters;
pub mod error;
mod files;
pub mod http;
pub mod mappings;
pub mod services;
pub mod storage;

pub struct Application {
    connections: services::connections::ConnectionService,
    data_directory: std::path::PathBuf,
    database: storage::database::DatabaseRuntime,
}

impl Application {
    pub async fn start(
        data_directory: std::path::PathBuf,
        provider_directory: std::path::PathBuf,
    ) -> Result<Self, storage::database::DatabaseError> {
        let database = storage::database::DatabaseRuntime::start(&data_directory).await?;
        let master_key = files::load_or_create_secret(&data_directory.join("master.key"))?;
        Ok(Self {
            connections: services::connections::ConnectionService::new(
                storage::connections::PostgresConnectionRepository::new(
                    database.pool(),
                    storage::connections::ConnectionMasterKey::new(master_key),
                ),
                services::providers::Providers::new(provider_directory),
            ),
            data_directory,
            database,
        })
    }

    pub async fn shutdown(self) -> Result<(), storage::database::DatabaseError> {
        self.database.shutdown().await
    }
}
