use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, serde::rfc3339};
use trakkin_provider_sdk::Source;
use uuid::Uuid;

use crate::{services::connections::NewConnection, storage::connections::ConnectionSummary};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::http) struct CreateConnectionRequest {
    provider_id: String,
    display_name: String,
    settings: BTreeMap<String, String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct ConnectionResponse {
    id: Uuid,
    provider_id: String,
    display_name: String,
    #[serde(with = "rfc3339")]
    created_at: OffsetDateTime,
}

#[derive(Serialize)]
pub(in crate::http) struct SourceResponse {
    key: String,
    name: String,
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

impl From<Source> for SourceResponse {
    fn from(source: Source) -> Self {
        Self {
            key: source.key,
            name: source.name,
        }
    }
}
