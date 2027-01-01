mod api;
mod lifecycle;
mod publisher;
mod sources;
mod support;

use crate::storage::{connections::ConnectionStore, providers::ProviderStore};

#[derive(Clone)]
pub struct ProviderService {
    store: ProviderStore,
    connections: Option<ConnectionStore>,
}

impl ProviderService {
    pub fn new(store: ProviderStore) -> Self {
        Self {
            store,
            connections: None,
        }
    }

    pub fn with_connections(mut self, connections: ConnectionStore) -> Self {
        self.connections = Some(connections);
        self
    }
}

#[cfg(all(test, unix, feature = "embedded-database"))]
mod tests;
