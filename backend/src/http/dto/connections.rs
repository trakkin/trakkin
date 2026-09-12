use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use trakkin_provider_sdk::ConfigurationField;
use utoipa::ToSchema;

use crate::{
    error::ApplicationError,
    http::dto::{catalog::SourceResponse, timestamp},
    services::connections::{ConnectionInspection, ConnectionStatus, ConnectionSummary},
};

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "The provider and initial configuration for a connection.")]
pub struct CreateConnectionRequest {
    pub provider_id: String,
    pub display_name: String,
    #[doc = "Non-secret configuration values by field key."]
    pub settings: BTreeMap<String, String>,
    #[doc = "Initial credentials by field key."]
    #[schema(write_only)]
    pub secrets: BTreeMap<String, String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Replaces the non-secret settings and patches named secrets.")]
pub struct ReconfigureConnectionRequest {
    #[doc = "Include every non-secret setting you want to keep."]
    pub settings: BTreeMap<String, String>,
    #[doc = "Send `null` to remove a secret. Omit its key to leave the stored secret unchanged."]
    #[schema(write_only)]
    pub secret_patches: BTreeMap<String, Option<String>>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "The new display name.")]
pub struct RenameConnectionRequest {
    pub display_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The configuration reported by the installed provider.")]
pub struct ConnectionInspectionResponse {
    pub fields: Vec<AdapterConfigurationFieldResponse>,
    pub settings: BTreeMap<String, String>,
    #[doc = "Names of secrets already stored. The values are not exposed."]
    pub configured_secret_keys: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A provider-defined configuration field.")]
pub struct AdapterConfigurationFieldResponse {
    #[doc = "Use this key when submitting a value."]
    pub key: String,
    pub display_name: String,
    pub required: bool,
    #[doc = "Mask the input and keep it out of logs."]
    pub secret: bool,
    pub placeholder: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A provider configuration. Secret values are never returned.")]
pub struct ConnectionResponse {
    pub id: String,
    pub provider_id: String,
    pub display_name: String,
    pub status: ConnectionStatusResponse,
    #[doc = "When the connection was created, in RFC 3339 format."]
    pub created_at: String,
    #[doc = "When the connection last changed, in RFC 3339 format."]
    pub updated_at: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A connection and the libraries found during discovery.")]
pub struct ConnectionDirectoryResponse {
    #[serde(flatten)]
    pub connection: ConnectionResponse,
    pub(in crate::http) sources: Vec<SourceResponse>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "`pending` means setup is incomplete. A `ready` connection can be used to discover libraries."
)]
pub enum ConnectionStatusResponse {
    Pending,
    Ready,
    Unavailable,
}

impl ConnectionInspectionResponse {
    pub fn from_inspection(inspection: ConnectionInspection) -> Self {
        Self {
            fields: inspection
                .description
                .into_iter()
                .map(AdapterConfigurationFieldResponse::from)
                .collect(),
            settings: inspection.settings,
            configured_secret_keys: inspection.configured_secret_keys,
        }
    }
}

impl From<ConfigurationField> for AdapterConfigurationFieldResponse {
    fn from(field: ConfigurationField) -> Self {
        Self {
            key: field.key,
            display_name: field.display_name,
            required: field.required,
            secret: field.secret,
            placeholder: field.placeholder,
        }
    }
}

impl ConnectionResponse {
    pub fn from_summary(summary: ConnectionSummary) -> Result<Self, ApplicationError> {
        Ok(Self {
            id: summary.connection_id.to_string(),
            provider_id: summary.provider_id,
            display_name: summary.display_name,
            status: ConnectionStatusResponse::from(summary.status),
            created_at: timestamp(summary.created_at)?,
            updated_at: timestamp(summary.updated_at)?,
        })
    }
}

impl From<ConnectionStatus> for ConnectionStatusResponse {
    fn from(status: ConnectionStatus) -> Self {
        match status {
            ConnectionStatus::Pending => Self::Pending,
            ConnectionStatus::Ready => Self::Ready,
            ConnectionStatus::Unavailable => Self::Unavailable,
        }
    }
}
