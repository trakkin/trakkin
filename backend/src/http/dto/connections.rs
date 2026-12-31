use serde::{Deserialize, Serialize};
use trakkin_provider_sdk::control::model::{
    AuthenticationMethod, AuthenticationPrompt, AuthenticationState, ConfigurationField,
    ConfigurationOption, ConfigurationValueKind, FieldProblem,
};
use trakkin_web::PublicUrl;
use utoipa::ToSchema;

use crate::{
    adapters::contract::{AdapterAuthenticationStep, AdapterSourceAvailability},
    error::ApplicationError,
    http::{
        dto::{
            images::{connection_icon, provider_icon, source_icon},
            scalars::{HexBytes, Signed64},
            sources::TermResponse,
            timestamp,
            value::ScalarValueDto,
        },
        error::{FieldProblemResponse, RetryAfterResponse},
    },
    services::connections::{
        self as service, ConnectionDeletionImpact, ConnectionDirectoryEntry, ConnectionInspection,
        ConnectionSourceSummary, ConnectionStatus, ConnectionSummary,
        StartedConnectionAuthentication,
    },
};

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "The provider and initial configuration for a connection.")]
pub struct CreateConnectionRequest {
    #[doc = "Provider ID in the form `<source UUID>/<published ID>`."]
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
#[schema(description = "The new display name in this workspace.")]
pub struct RenameConnectionRequest {
    pub display_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "How Trakkin notices changes on its own. With neither, it only checks on request or when a webhook reports a change."
)]
pub struct ConnectionChecks {
    #[doc = "Follow libraries between scans while an automatic policy reads from them, if the provider can."]
    pub follow: bool,
    #[serde(deserialize_with = "Option::deserialize")]
    #[doc = "Scan every library at these times. Use five cron fields in UTC: minute, hour, day of month, month and day of week."]
    #[schema(required = true, example = "0 6 * * 1-5")]
    pub timer: Option<String>,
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
    #[serde(default)]
    #[doc = "Queue scans of all selected, available libraries as part of the save."]
    pub scan: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Disconnect the provider account or remove the connection entirely.",
    examples(json!({"confirmed": true, "forget": false}))
)]
pub struct DeleteConnectionRequest {
    #[doc = "Must be true for either operation."]
    pub confirmed: bool,
    #[serde(default)]
    #[doc = "When false, keep local library data for reconnection. When true, also delete the local libraries and their policies."]
    pub forget: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Counts of the local records and sessions tied to a connection before disconnection."
)]
pub struct ConnectionDeletionImpactResponse {
    pub connection_id: String,
    pub source_count: Signed64,
    pub discovery_count: Signed64,
    pub active_discovery_count: Signed64,
    pub authentication_session_count: Signed64,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Starts one sign-in attempt using a method returned by inspection.")]
pub struct StartAuthenticationRequest {
    #[doc = "The method key, not its display name."]
    pub method: String,
    #[doc = "Inputs for the chosen method. Send an empty array if it takes no inputs."]
    pub values: Vec<AdapterSettingRequest>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "The response to a sign-in prompt. Use an empty `values` array to poll for approval.",
    examples(json!({"values": []}))
)]
pub struct ContinueAuthenticationRequest {
    pub values: Vec<AdapterSettingRequest>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The configuration and sign-in options reported by the installed provider.")]
pub struct ConnectionInspectionResponse {
    pub fields: Vec<AdapterConfigurationFieldResponse>,
    #[doc = "Problems with the currently saved settings."]
    pub field_problems: Vec<FieldProblemResponse>,
    pub authentication_methods: Vec<AuthenticationMethodResponse>,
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
#[schema(description = "A provider-defined field for configuration or sign-in.")]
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
#[schema(description = "A sign-in method supported by the provider.")]
pub struct AuthenticationMethodResponse {
    #[doc = "Pass this value as `method` when starting authentication."]
    pub key: String,
    pub display_name: String,
    pub interactions: Vec<TermResponse>,
    #[doc = "Inputs required to start the method. Later prompts may request different fields."]
    pub fields: Vec<AdapterConfigurationFieldResponse>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The current step of a sign-in attempt.")]
pub struct AuthenticationStepResponse {
    #[doc = "Keep this attempt ID for continuation or cancellation."]
    pub id: String,
    pub status: AuthenticationStatusResponse,
    pub prompt: Option<AuthenticationPromptResponse>,
    #[doc = "Accounts returned on successful sign-in."]
    pub accounts: Vec<AuthenticationAccountResponse>,
    #[doc = "Wait at least this long before polling again."]
    pub retry_after: Option<RetryAfterResponse>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "`waiting` allows polling. `inputRequired` asks the user to respond to the prompt. The other states end the attempt."
)]
pub enum AuthenticationStatusResponse {
    Waiting,
    InputRequired,
    Completed,
    Cancelled,
    Expired,
    Unsupported,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Instructions for the next sign-in step.")]
pub struct AuthenticationPromptResponse {
    pub message: String,
    #[doc = "Where the user can authorize access, if the provider offers browser sign-in."]
    pub verification_url: String,
    #[doc = "Code to enter at the verification URL, when supplied."]
    pub user_code: String,
    #[doc = "Values to send with the next continuation request."]
    pub fields: Vec<AdapterConfigurationFieldResponse>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "An account the provider identified during sign-in. A single connection can have several accounts."
)]
pub struct AuthenticationAccountResponse {
    pub key: trakkin_provider_sdk::common::Key,
    pub display_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A provider configuration in a workspace. Secret values are never returned."
)]
pub struct ConnectionResponse {
    pub id: String,
    #[doc = "Provider ID in the form `<source UUID>/<published ID>`."]
    pub provider_id: String,
    pub display_name: String,
    pub status: ConnectionStatusResponse,
    pub checks: ConnectionChecks,
    #[doc = "When the connection was created, in RFC 3339 format."]
    pub created_at: String,
    #[doc = "When the connection last changed, in RFC 3339 format."]
    pub updated_at: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A connection with its provider name and the libraries found during discovery."
)]
pub struct ConnectionDirectoryResponse {
    #[serde(flatten)]
    pub connection: ConnectionResponse,
    #[doc = "Path to a picture that identifies the connection, such as a profile picture."]
    #[schema(required = true)]
    pub icon: Option<String>,
    pub provider_name: Option<String>,
    #[doc = "Path to the provider's icon."]
    #[schema(required = true)]
    pub provider_icon: Option<String>,
    pub discovery_error: Option<String>,
    #[doc = "Next automatic connection attempt, in Unix milliseconds."]
    pub retry_at: Option<i64>,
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
    Disabled,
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
    #[doc = "Path to a picture that identifies the library."]
    #[schema(required = true)]
    pub icon: Option<String>,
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

impl From<service::ConnectionChecks> for ConnectionChecks {
    fn from(checks: service::ConnectionChecks) -> Self {
        Self {
            follow: checks.follow,
            timer: checks.timer,
        }
    }
}

impl From<ConnectionChecks> for service::ConnectionChecks {
    fn from(checks: ConnectionChecks) -> Self {
        Self {
            follow: checks.follow,
            timer: checks.timer,
        }
    }
}

impl From<ConnectionDeletionImpact> for ConnectionDeletionImpactResponse {
    fn from(impact: ConnectionDeletionImpact) -> Self {
        Self {
            connection_id: impact.connection_id.to_string(),
            source_count: Signed64(impact.source_count),
            discovery_count: Signed64(impact.discovery_count),
            active_discovery_count: Signed64(impact.active_discovery_count),
            authentication_session_count: Signed64(impact.authentication_session_count),
        }
    }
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
            authentication_methods: inspection
                .authentication_methods
                .into_iter()
                .map(AuthenticationMethodResponse::from)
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

impl AuthenticationStepResponse {
    pub fn from_started(started: StartedConnectionAuthentication) -> Self {
        Self::from_step(started.authentication_id, started.step)
    }

    pub fn from_step(authentication_id: uuid::Uuid, step: AdapterAuthenticationStep) -> Self {
        use AuthenticationStatusResponse as Status;

        let (status, prompt, accounts, retry_after) = match step.state {
            AuthenticationState::Waiting {
                prompt,
                retry_after,
            } => (Status::Waiting, prompt, Vec::new(), retry_after),
            AuthenticationState::InputRequired {
                prompt,
                retry_after,
            } => (Status::InputRequired, Some(prompt), Vec::new(), retry_after),
            AuthenticationState::Completed { accounts, .. } => {
                (Status::Completed, None, accounts, None)
            }
            AuthenticationState::Cancelled => (Status::Cancelled, None, Vec::new(), None),
            AuthenticationState::Unsupported => (Status::Unsupported, None, Vec::new(), None),
            AuthenticationState::Expired => (Status::Expired, None, Vec::new(), None),
        };
        Self {
            id: authentication_id.to_string(),
            status,
            prompt: prompt.map(AuthenticationPromptResponse::from),
            accounts: accounts
                .into_iter()
                .map(|account| AuthenticationAccountResponse {
                    key: account.key,
                    display_name: account.display_name,
                })
                .collect(),
            retry_after: retry_after.map(|delay| RetryAfterResponse {
                seconds: Signed64(delay.as_secs() as i64),
                nanoseconds: delay.subsec_nanos() as i32,
            }),
        }
    }

    pub fn cancelled(authentication_id: uuid::Uuid) -> Self {
        Self {
            id: authentication_id.to_string(),
            status: AuthenticationStatusResponse::Cancelled,
            prompt: None,
            accounts: Vec::new(),
            retry_after: None,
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

impl From<AuthenticationMethod> for AuthenticationMethodResponse {
    fn from(method: AuthenticationMethod) -> Self {
        Self {
            key: method.key,
            display_name: method.display_name,
            interactions: method
                .interactions
                .into_iter()
                .map(|term| TermResponse {
                    namespace: term.namespace,
                    name: term.name,
                })
                .collect(),
            fields: method
                .fields
                .into_iter()
                .map(AdapterConfigurationFieldResponse::from)
                .collect(),
        }
    }
}

impl From<AuthenticationPrompt> for AuthenticationPromptResponse {
    fn from(prompt: AuthenticationPrompt) -> Self {
        Self {
            message: prompt.message,
            verification_url: prompt.verification_url,
            user_code: prompt.user_code,
            fields: prompt
                .fields
                .into_iter()
                .map(AdapterConfigurationFieldResponse::from)
                .collect(),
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
            checks: summary.checks.into(),
            created_at: timestamp(summary.created_at)?,
            updated_at: timestamp(summary.updated_at)?,
        })
    }
}

impl ConnectionDirectoryResponse {
    pub(in crate::http) fn from_entry(
        entry: ConnectionDirectoryEntry,
        public_url: &PublicUrl,
    ) -> Result<Self, ApplicationError> {
        let connection = entry.connection;
        Ok(Self {
            icon: entry
                .icon
                .then(|| connection_icon(connection.connection_id, public_url)),
            provider_name: entry.provider_name,
            discovery_error: entry.discovery_error,
            retry_at: entry.retry_at,
            provider_icon: entry
                .provider_icon
                .then(|| provider_icon(&connection.provider_id, public_url)),
            connection: ConnectionResponse::from_summary(connection)?,
            sources: entry
                .sources
                .into_iter()
                .map(|source| ConnectionSourceResponse::from_summary(source, public_url))
                .collect(),
        })
    }
}

impl ConnectionSourceResponse {
    pub(in crate::http) fn from_summary(
        summary: ConnectionSourceSummary,
        public_url: &PublicUrl,
    ) -> Self {
        Self {
            id: summary.source_id.to_string(),
            included: summary.included,
            account_id: summary.account_id.to_string(),
            account_display_name: summary.account_display_name,
            display_name: summary.display_name,
            icon: summary
                .icon
                .then(|| source_icon(summary.source_id, public_url)),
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
            ConnectionStatus::Disabled => Self::Disabled,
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
