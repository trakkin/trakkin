use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, serde::rfc3339};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::dto::providers::ConfigurationFieldResponse,
    services::connections::{ConnectionConfiguration, NewConnection},
    storage::connections::ConnectionSummary,
};

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::http) struct CreateConnectionRequest {
    provider_id: String,
    display_name: String,
    settings: BTreeMap<String, String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::http) struct RenameConnectionRequest {
    pub(in crate::http) display_name: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct ReconfigureConnectionRequest {
    pub(in crate::http) settings: BTreeMap<String, String>,
}

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct ConnectionConfigurationResponse {
    fields: Vec<ConfigurationFieldResponse>,
    settings: BTreeMap<String, String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct ConnectionResponse {
    id: Uuid,
    provider_id: String,
    display_name: String,
    #[serde(with = "rfc3339")]
    created_at: OffsetDateTime,
}

impl From<CreateConnectionRequest> for NewConnection {
    fn from(request: CreateConnectionRequest) -> Self {
        Self {
            provider_id: request.provider_id,
            display_name: request.display_name,
            settings: request.settings,
        }
    }
}

impl From<ConnectionConfiguration> for ConnectionConfigurationResponse {
    fn from(configuration: ConnectionConfiguration) -> Self {
        Self {
            fields: configuration.fields.into_iter().map(Into::into).collect(),
            settings: configuration.settings,
        }
    }
}

impl From<ConnectionSummary> for ConnectionResponse {
    fn from(connection: ConnectionSummary) -> Self {
        Self {
            id: connection.id,
            provider_id: connection.provider_id,
            display_name: connection.display_name,
            created_at: connection.created_at,
        }
    }
}
