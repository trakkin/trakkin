use serde::{Deserialize, Serialize};
use trakkin_provider_sdk::control::model::{
    ConfigurationField, ConfigurationOption, ConfigurationValueKind, FieldProblem,
};
use utoipa::ToSchema;

use crate::{
    adapters::contract::AdapterSourceAvailability,
    error::ApplicationError,
    http::{
        dto::{scalars::HexBytes, sources::TermResponse, timestamp, value::ScalarValueDto},
        error::FieldProblemResponse,
    },
    services::connections::{
        ConnectionInspection, ConnectionSourceSummary, ConnectionStatus, ConnectionSummary,
    },
};

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "The provider and initial configuration for a connection.")]
pub struct CreateConnectionRequest {
    pub provider_id: String,
    pub display_name: String,
    #[doc = "Non-secret configuration values."]
    pub settings: Vec<AdapterSettingRequest>,
    #[doc = "Initial credentials, encoded as hexadecimal bytes."]
    pub secrets: Vec<AdapterSecretRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "A field key and a typed value matching the provider's field definition.")]
pub struct AdapterSettingRequest {
    pub key: String,
    pub value: ScalarValueDto,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "A secret field and its raw bytes, encoded as lowercase hex.")]
pub struct AdapterSecretRequest {
    pub key: String,
    #[schema(write_only)]
    pub value: HexBytes,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Replaces the non-secret settings and patches named secrets.")]
pub struct ReconfigureConnectionRequest {
    #[doc = "Include every non-secret setting you want to keep."]
    pub settings: Vec<AdapterSettingRequest>,
    #[doc = "Omit a key from this list to leave the stored secret unchanged."]
    pub secret_patches: Vec<AdapterSecretPatchRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Set one secret by supplying `value`. Omit `value` or send `null` to remove the secret."
)]
pub struct AdapterSecretPatchRequest {
    pub key: String,
    #[schema(write_only)]
    pub value: Option<HexBytes>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "The new display name.")]
pub struct RenameConnectionRequest {
    pub display_name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "The complete selection for this connection.",
    examples(
        json!({
            "sourceIds": ["3b9384a5-65f5-4486-adde-dac0bc95177a"],
            "confirmSynchronizationImpact": false
        })
    )
)]
pub struct SelectConnectionSourcesRequest {
    #[doc = "Libraries to include. An empty list deselects every library on this connection."]
    pub source_ids: Vec<uuid::Uuid>,
    #[serde(default)]
    #[doc = "Set only after the user accepts the effect on synchronization policies."]
    pub confirm_synchronization_impact: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The configuration reported by the installed provider.")]
pub struct ConnectionInspectionResponse {
    pub fields: Vec<AdapterConfigurationFieldResponse>,
    #[doc = "Problems with the currently saved settings."]
    pub field_problems: Vec<FieldProblemResponse>,
    pub settings: Vec<AdapterSettingResponse>,
    #[doc = "Names of secrets already stored. The values are not exposed."]
    pub configured_secret_keys: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "A saved, non-secret configuration value.")]
pub struct AdapterSettingResponse {
    pub key: String,
    pub value: ScalarValueDto,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A provider-defined configuration field.")]
pub struct AdapterConfigurationFieldResponse {
    #[doc = "Use this key when submitting a value."]
    pub key: String,
    pub display_name: String,
    pub value_kind: AdapterValueKindResponse,
    pub required: bool,
    #[doc = "Mask the input and keep it out of logs."]
    pub secret: bool,
    pub options: Vec<AdapterConfigurationOptionResponse>,
    #[doc = "When true, the provider accepts only the listed values."]
    pub options_only: bool,
    pub default_value: Option<ScalarValueDto>,
    #[doc = "An input hint, not a default value."]
    pub placeholder: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The input type expected by the provider. For `timestamp`, use the `timestampMilliseconds` scalar variant."
)]
pub enum AdapterValueKindResponse {
    Text,
    Integer,
    Decimal,
    Boolean,
    Timestamp,
    Bytes,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A suggested value. Display the label but submit the typed value.")]
pub struct AdapterConfigurationOptionResponse {
    pub value: ScalarValueDto,
    pub display_name: String,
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

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A connection and the libraries found during discovery.")]
pub struct ConnectionDirectoryResponse {
    #[serde(flatten)]
    pub connection: ConnectionResponse,
    pub sources: Vec<ConnectionSourceResponse>,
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

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "One library found on a provider account.")]
pub struct ConnectionSourceResponse {
    #[doc = "The source UUID used in catalog paths and synchronization policies."]
    pub id: String,
    #[doc = "Whether the user has selected this library. Availability is reported separately."]
    pub included: bool,
    #[doc = "Trakkin's ID for the account that owns the library."]
    pub account_id: String,
    pub account_display_name: String,
    pub display_name: String,
    pub kind: TermResponse,
    pub availability: SourceAvailabilityResponse,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Whether discovery can reach the library, temporarily cannot reach it, or no longer lists it."
)]
pub enum SourceAvailabilityResponse {
    Available,
    Unavailable,
    Removed,
}

impl ConnectionInspectionResponse {
    pub fn from_inspection(inspection: ConnectionInspection) -> Self {
        Self {
            fields: inspection
                .description
                .into_iter()
                .map(AdapterConfigurationFieldResponse::from)
                .collect(),
            field_problems: inspection
                .validation
                .into_iter()
                .map(FieldProblemResponse::from)
                .collect(),
            settings: inspection
                .settings
                .into_iter()
                .map(|setting| AdapterSettingResponse {
                    key: setting.key,
                    value: ScalarValueDto::from(setting.value),
                })
                .collect(),
            configured_secret_keys: inspection.configured_secret_keys,
        }
    }
}

impl From<ConfigurationField> for AdapterConfigurationFieldResponse {
    fn from(field: ConfigurationField) -> Self {
        let (options, default_value) = if field.secret {
            (Vec::new(), None)
        } else {
            (
                field
                    .options
                    .into_iter()
                    .map(AdapterConfigurationOptionResponse::from)
                    .collect(),
                field.default_value.map(Into::into),
            )
        };
        Self {
            key: field.key,
            display_name: field.display_name,
            value_kind: AdapterValueKindResponse::from(field.value_kind),
            required: field.required,
            secret: field.secret,
            options,
            options_only: field.options_only,
            default_value,
            placeholder: field.placeholder,
        }
    }
}

impl From<ConfigurationOption> for AdapterConfigurationOptionResponse {
    fn from(option: ConfigurationOption) -> Self {
        Self {
            value: option.value.into(),
            display_name: option.display_name,
        }
    }
}

impl From<FieldProblem> for FieldProblemResponse {
    fn from(problem: FieldProblem) -> Self {
        Self {
            path: problem.path,
            code: problem.code,
            message: problem.message,
        }
    }
}

impl From<ConfigurationValueKind> for AdapterValueKindResponse {
    fn from(kind: ConfigurationValueKind) -> Self {
        match kind {
            ConfigurationValueKind::Text => Self::Text,
            ConfigurationValueKind::Integer => Self::Integer,
            ConfigurationValueKind::Decimal => Self::Decimal,
            ConfigurationValueKind::Boolean => Self::Boolean,
            ConfigurationValueKind::Timestamp => Self::Timestamp,
            ConfigurationValueKind::Bytes => Self::Bytes,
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

impl ConnectionSourceResponse {
    pub(in crate::http) fn from_summary(summary: ConnectionSourceSummary) -> Self {
        Self {
            id: summary.source_id.to_string(),
            included: summary.included,
            account_id: summary.account_id.to_string(),
            account_display_name: summary.account_display_name,
            display_name: summary.display_name,
            kind: TermResponse {
                namespace: summary.kind.namespace,
                name: summary.kind.name,
            },
            availability: SourceAvailabilityResponse::from(summary.availability),
        }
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

impl From<AdapterSourceAvailability> for SourceAvailabilityResponse {
    fn from(availability: AdapterSourceAvailability) -> Self {
        match availability {
            AdapterSourceAvailability::Available => Self::Available,
            AdapterSourceAvailability::Unavailable => Self::Unavailable,
            AdapterSourceAvailability::Removed => Self::Removed,
        }
    }
}
