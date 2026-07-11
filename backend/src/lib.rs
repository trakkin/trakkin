pub mod connections;
pub mod error;
mod files;
pub mod http;
pub mod mappings;
mod provider;
pub mod providers;
pub mod storage;
pub mod sync;

pub struct Application {
    connections: connections::ConnectionService,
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
            connections: connections::ConnectionService::new(
                storage::connections::PostgresConnectionRepository::new(
                    database.pool(),
                    storage::connections::ConnectionMasterKey::new(master_key),
                ),
                providers::Providers::new(provider_directory),
            ),
            data_directory,
            database,
        })
    }

    pub async fn shutdown(self) -> Result<(), storage::database::DatabaseError> {
        self.database.shutdown().await
    }
}
