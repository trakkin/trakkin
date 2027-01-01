use serde::{Deserialize, Serialize};
use trakkin_provider_sdk::control;
use trakkin_web::{FieldProblem, PublicUrl};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::dto::{
        images::{connection_icon, library_icon, provider_icon},
        scalars::{ConfigurationScalar, HexBytes},
        timestamp,
    },
    models::connections::{self, ConnectionChecks, ConnectionStatus, LibraryAvailability},
};

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "The provider and initial configuration for a connection.")]
pub struct CreateConnectionRequest {
    /// Provider ID in the form `<source UUID>/<published ID>`.
    pub provider_id: String,
    pub display_name: String,
    /// Non-secret configuration values.
    pub settings: Vec<ConfigurationValue>,
    /// Initial credentials, encoded as hexadecimal bytes.
    pub secrets: Vec<SecretValue>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "A field key and a typed value matching the provider's field definition.")]
pub struct ConfigurationValue {
    pub key: String,
    pub value: ConfigurationScalar,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "A secret field and its raw bytes, encoded as lowercase hex.")]
pub struct SecretValue {
    pub key: String,
    #[schema(write_only)]
    pub value: HexBytes,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Replaces the non-secret settings and patches named secrets.")]
pub struct UpdateConnectionConfigurationRequest {
    /// Include every non-secret setting you want to keep.
    pub settings: Vec<ConfigurationValue>,
    /// Omit a key from this list to leave the stored secret unchanged.
    pub secret_patches: Vec<SecretPatch>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Set one secret by supplying `value`. Omit `value` or send `null` to remove the secret."
)]
pub struct SecretPatch {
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

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "The complete selection for this connection.",
    examples(
        json!({
            "libraryIds": ["3b9384a5-65f5-4486-adde-dac0bc95177a"],
            "confirmSynchronizationImpact": false
        })
    )
)]
pub struct SelectConnectionLibrariesRequest {
    /// Libraries to include. An empty list deselects every library on this connection.
    pub library_ids: Vec<Uuid>,
    #[serde(default)]
    /// Set only after the user accepts the effect on synchronization policies.
    pub confirm_synchronization_impact: bool,
    #[serde(default)]
    /// Queue scans of all selected, available libraries as part of the save.
    pub scan: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Disconnect the provider account or remove the connection entirely.",
    examples(json!({"forget": false}))
)]
pub struct DeleteConnectionRequest {
    #[serde(default)]
    /// When false, keep local library data for reconnection. When true, also delete the local libraries and their policies.
    pub forget: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Starts one sign-in attempt using a method returned by inspection.")]
pub struct StartAuthenticationRequest {
    /// The method key, not its display name.
    pub method: String,
    /// Inputs for the chosen method. Send an empty array if it takes no inputs.
    pub values: Vec<ConfigurationValue>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "The response to a sign-in prompt. Use an empty `values` array to poll for approval.",
    examples(json!({"values": []}))
)]
pub struct ContinueAuthenticationRequest {
    pub values: Vec<ConfigurationValue>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The configuration and sign-in options reported by the installed provider.")]
pub struct ConnectionInspection {
    pub fields: Vec<ConfigurationField>,
    /// Problems with the currently saved settings.
    pub field_problems: Vec<FieldProblem>,
    pub authentication_methods: Vec<AuthenticationMethod>,
    pub settings: Vec<ConfigurationValue>,
    /// Names of secrets already stored. The values are not exposed.
    pub configured_secret_keys: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A provider-defined field for configuration or sign-in.")]
pub struct ConfigurationField {
    /// Use this key when submitting a value.
    pub key: String,
    pub display_name: String,
    pub value_kind: ConfigurationValueKind,
    pub required: bool,
    /// Mask the input and keep it out of logs.
    pub secret: bool,
    pub options: Vec<ConfigurationOption>,
    /// When true, the provider accepts only the listed values.
    pub options_only: bool,
    pub default_value: Option<ConfigurationScalar>,
    /// An input hint, not a default value.
    pub placeholder: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "The input type expected by the provider. For `timestamp`, use the `timestamp_milliseconds` scalar variant."
)]
pub enum ConfigurationValueKind {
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
pub struct ConfigurationOption {
    pub value: ConfigurationScalar,
    pub display_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A sign-in method supported by the provider.")]
pub struct AuthenticationMethod {
    /// Pass this value as `method` when starting authentication.
    pub key: String,
    pub display_name: String,
    pub interactions: Vec<Term>,
    /// Inputs required to start the method. Later prompts may request different fields.
    pub fields: Vec<ConfigurationField>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The current step of a sign-in attempt.")]
pub struct AuthenticationStep {
    /// Keep this attempt ID for continuation or cancellation.
    pub id: Uuid,
    pub status: AuthenticationStatus,
    pub prompt: Option<AuthenticationPrompt>,
    /// Accounts returned on successful sign-in.
    pub accounts: Vec<AuthenticationAccount>,
    /// Wait at least this long before polling again.
    pub retry_after_milliseconds: Option<i64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "`waiting` allows polling. `input_required` asks the user to respond to the prompt. The other states end the attempt."
)]
pub enum AuthenticationStatus {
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
pub struct AuthenticationPrompt {
    pub message: String,
    /// Where the user can authorize access, if the provider offers browser sign-in.
    pub verification_url: String,
    /// Code to enter at the verification URL, when supplied.
    pub user_code: String,
    /// Values to send with the next continuation request.
    pub fields: Vec<ConfigurationField>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "An account the provider identified during sign-in. A single connection can have several accounts."
)]
pub struct AuthenticationAccount {
    pub key: trakkin_provider_sdk::common::Key,
    pub display_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A provider configuration in a workspace. Secret values are never returned."
)]
pub struct Connection {
    pub id: Uuid,
    /// Provider ID in the form `<source UUID>/<published ID>`.
    pub provider_id: String,
    pub display_name: String,
    pub status: ConnectionStatus,
    pub checks: ConnectionChecks,
    /// When the connection was created, in Unix milliseconds.
    pub created_at: i64,
    /// When the connection last changed, in Unix milliseconds.
    pub updated_at: i64,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A connection with its provider name and the libraries found during discovery."
)]
pub struct ConnectionDirectoryEntry {
    #[serde(flatten)]
    pub connection: Connection,
    /// Path to a picture that identifies the connection, such as a profile picture.
    #[schema(required = true)]
    pub icon: Option<String>,
    pub provider_name: Option<String>,
    /// Path to the provider's icon.
    #[schema(required = true)]
    pub provider_icon: Option<String>,
    pub discovery_error: Option<String>,
    /// Next automatic connection attempt, in Unix milliseconds.
    pub retry_at: Option<i64>,
    pub libraries: Vec<ConnectionLibrary>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "One library found on a provider account.")]
pub struct ConnectionLibrary {
    /// The library UUID used in catalog paths and synchronization policies.
    pub id: Uuid,
    /// Whether the user has selected this library. Availability is reported separately.
    pub included: bool,
    /// Trakkin's ID for the account that owns the library.
    pub account_id: Uuid,
    pub account_display_name: String,
    pub display_name: String,
    /// Path to a picture that identifies the library.
    #[schema(required = true)]
    pub icon: Option<String>,
    pub kind: Term,
    pub availability: LibraryAvailability,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "A name qualified by the vocabulary that defines it.")]
pub struct Term {
    pub namespace: String,
    pub name: String,
}

impl ConnectionInspection {
    pub fn from_inspection(inspection: connections::ConnectionInspection) -> Self {
        Self {
            fields: inspection
                .fields
                .into_iter()
                .map(ConfigurationField::from)
                .collect(),
            field_problems: inspection
                .problems
                .into_iter()
                .map(|problem| FieldProblem {
                    path: problem.path,
                    code: problem.code,
                    message: problem.message,
                })
                .collect(),
            authentication_methods: inspection
                .authentication_methods
                .into_iter()
                .map(AuthenticationMethod::from)
                .collect(),
            settings: inspection
                .settings
                .into_iter()
                .map(|setting| ConfigurationValue {
                    key: setting.key,
                    value: ConfigurationScalar::from(setting.value),
                })
                .collect(),
            configured_secret_keys: inspection.configured_secret_keys,
        }
    }
}

impl AuthenticationStep {
    pub fn from_step(authentication_id: Uuid, step: control::AuthenticationProgress) -> Self {
        use AuthenticationStatus as Status;

        let (status, prompt, accounts, retry_after) = match step.state {
            control::AuthenticationState::Waiting {
                prompt,
                retry_after,
            } => (Status::Waiting, prompt, Vec::new(), retry_after),
            control::AuthenticationState::InputRequired {
                prompt,
                retry_after,
            } => (Status::InputRequired, Some(prompt), Vec::new(), retry_after),
            control::AuthenticationState::Completed { accounts, .. } => {
                (Status::Completed, None, accounts, None)
            }
            control::AuthenticationState::Cancelled => (Status::Cancelled, None, Vec::new(), None),
            control::AuthenticationState::Unsupported => {
                (Status::Unsupported, None, Vec::new(), None)
            }
            control::AuthenticationState::Expired => (Status::Expired, None, Vec::new(), None),
        };
        Self {
            id: authentication_id,
            status,
            prompt: prompt.map(AuthenticationPrompt::from),
            accounts: accounts
                .into_iter()
                .map(|account| AuthenticationAccount {
                    key: account.key,
                    display_name: account.display_name,
                })
                .collect(),
            retry_after_milliseconds: retry_after.map(|delay| {
                i64::try_from(delay.as_nanos().div_ceil(1_000_000)).unwrap_or(i64::MAX)
            }),
        }
    }

    pub fn cancelled(authentication_id: Uuid) -> Self {
        Self {
            id: authentication_id,
            status: AuthenticationStatus::Cancelled,
            prompt: None,
            accounts: Vec::new(),
            retry_after_milliseconds: None,
        }
    }
}

impl From<control::ConfigurationField> for ConfigurationField {
    fn from(field: control::ConfigurationField) -> Self {
        let (options, default_value) = if field.secret {
            (Vec::new(), None)
        } else {
            (
                field
                    .options
                    .into_iter()
                    .map(ConfigurationOption::from)
                    .collect(),
                field.default_value.map(Into::into),
            )
        };
        Self {
            key: field.key,
            display_name: field.display_name,
            value_kind: ConfigurationValueKind::from(field.value_kind),
            required: field.required,
            secret: field.secret,
            options,
            options_only: field.options_only,
            default_value,
            placeholder: field.placeholder,
        }
    }
}

impl From<control::ConfigurationOption> for ConfigurationOption {
    fn from(option: control::ConfigurationOption) -> Self {
        Self {
            value: option.value.into(),
            display_name: option.display_name,
        }
    }
}

impl From<control::AuthenticationMethod> for AuthenticationMethod {
    fn from(method: control::AuthenticationMethod) -> Self {
        Self {
            key: method.key,
            display_name: method.display_name,
            interactions: method
                .interactions
                .into_iter()
                .map(|term| Term {
                    namespace: term.namespace,
                    name: term.name,
                })
                .collect(),
            fields: method
                .fields
                .into_iter()
                .map(ConfigurationField::from)
                .collect(),
        }
    }
}

impl From<control::AuthenticationPrompt> for AuthenticationPrompt {
    fn from(prompt: control::AuthenticationPrompt) -> Self {
        Self {
            message: prompt.message,
            verification_url: prompt.verification_url,
            user_code: prompt.user_code,
            fields: prompt
                .fields
                .into_iter()
                .map(ConfigurationField::from)
                .collect(),
        }
    }
}

impl From<control::ConfigurationValueKind> for ConfigurationValueKind {
    fn from(kind: control::ConfigurationValueKind) -> Self {
        match kind {
            control::ConfigurationValueKind::Text => Self::Text,
            control::ConfigurationValueKind::Integer => Self::Integer,
            control::ConfigurationValueKind::Decimal => Self::Decimal,
            control::ConfigurationValueKind::Boolean => Self::Boolean,
            control::ConfigurationValueKind::Timestamp => Self::Timestamp,
            control::ConfigurationValueKind::Bytes => Self::Bytes,
        }
    }
}

impl From<connections::Connection> for Connection {
    fn from(summary: connections::Connection) -> Self {
        Self {
            id: summary.id,
            provider_id: summary.provider_id,
            display_name: summary.display_name,
            status: summary.status,
            checks: summary.checks,
            created_at: timestamp(summary.created_at),
            updated_at: timestamp(summary.updated_at),
        }
    }
}

impl ConnectionDirectoryEntry {
    pub(in crate::http) fn new(
        entry: connections::ConnectionDirectoryEntry,
        public_url: &PublicUrl,
    ) -> Self {
        let connection = entry.connection;
        Self {
            icon: entry
                .icon
                .then(|| connection_icon(connection.id, public_url)),
            provider_name: entry.provider_name,
            discovery_error: entry.discovery_error,
            retry_at: entry.retry_at.map(timestamp),
            provider_icon: entry
                .provider_icon
                .then(|| provider_icon(&connection.provider_id, public_url)),
            connection: Connection::from(connection),
            libraries: ConnectionLibrary::list(entry.libraries, public_url),
        }
    }
}

impl ConnectionLibrary {
    pub(in crate::http) fn list(
        libraries: Vec<connections::ConnectionLibrary>,
        public_url: &PublicUrl,
    ) -> Vec<Self> {
        libraries
            .into_iter()
            .map(|library| Self::new(library, public_url))
            .collect()
    }

    fn new(summary: connections::ConnectionLibrary, public_url: &PublicUrl) -> Self {
        Self {
            id: summary.id,
            included: summary.included,
            account_id: summary.account_id,
            account_display_name: summary.account_display_name,
            display_name: summary.display_name,
            icon: summary.icon.then(|| library_icon(summary.id, public_url)),
            kind: Term {
                namespace: summary.kind.namespace,
                name: summary.kind.name,
            },
            availability: summary.availability,
        }
    }
}
