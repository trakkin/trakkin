pub mod connections;
pub mod error;
mod files;
pub mod http;
pub mod mappings;
mod provider;
pub mod sync;

pub struct Application {
    connections: connections::Connections,
    data_directory: std::path::PathBuf,
}

impl Application {
    pub fn new(data_directory: std::path::PathBuf) -> Result<Self, connections::LoadError> {
        Ok(Self {
            connections: connections::Connections::load(&data_directory)?,
            data_directory,
        })
    }
}
