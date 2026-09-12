mod coordinator;
pub mod discovery;
mod service;

pub use coordinator::ConnectionCoordinator;
pub use service::ConnectionService;

use std::collections::BTreeMap;

use time::OffsetDateTime;
use uuid::Uuid;

use crate::{adapters::contract::AdapterConnectionDescription, models::catalog::Source};

pub struct CreateConnection {
    pub connection_id: Uuid,
    pub provider_id: String,
    pub display_name: String,
    pub settings: BTreeMap<String, String>,
    pub secrets: BTreeMap<String, String>,
    pub created_at: OffsetDateTime,
}

pub struct StoredConnection {
    pub connection_id: Uuid,
    pub provider_id: String,
    pub status: ConnectionStatus,
    pub settings: BTreeMap<String, String>,
    pub secrets: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectionStatus {
    Pending,
    Ready,
    Unavailable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConnectionSummary {
    pub connection_id: Uuid,
    pub provider_id: String,
    pub display_name: String,
    pub status: ConnectionStatus,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RenameConnection {
    pub connection_id: Uuid,
    pub display_name: String,
    pub renamed_at: OffsetDateTime,
}

pub struct ReconfigureConnection {
    pub connection_id: Uuid,
    pub settings: BTreeMap<String, String>,
    pub secret_patches: BTreeMap<String, Option<String>>,
    pub reconfigured_at: OffsetDateTime,
}

pub struct ConnectionDirectoryEntry {
    pub connection: ConnectionSummary,
    pub sources: Vec<Source>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MarkConnectionUnavailable {
    pub connection_id: Uuid,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct OpenConnection {
    pub discovery_id: Uuid,
    pub opened_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InspectConnection {
    pub connection_id: Uuid,
    pub process_instance_id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionInspection {
    pub description: AdapterConnectionDescription,
    pub settings: BTreeMap<String, String>,
    pub configured_secret_keys: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpenedConnection {
    pub connection_id: Uuid,
    pub source_count: usize,
    pub replaced_session: bool,
}

impl StoredConnection {
    pub(crate) fn configuration(&self) -> BTreeMap<String, String> {
        let settings = self.settings.iter().chain(&self.secrets);
        settings
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    }
}
