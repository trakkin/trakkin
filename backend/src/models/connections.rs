use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use time::OffsetDateTime;
use trakkin_provider_sdk::control::{
    self, AuthenticationMethod, AuthenticationProgress, ConfigurationField, ConfigurationValue,
    ConnectionConfiguration, DiscoverLibrariesResult, FieldProblem, OpenConnectionResult,
    SecretPatch, SecretValue, Secrets, Term,
};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::error::ApplicationError;

#[derive(Clone, Debug, Eq, PartialEq, FromRow)]
pub struct Connection {
    pub id: Uuid,
    pub user_id: Uuid,
    pub provider_id: String,
    pub display_name: String,
    pub status: ConnectionStatus,
    #[sqlx(flatten)]
    pub checks: ConnectionChecks,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, sqlx::Type, ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[schema(
    description = "`pending` means setup is incomplete. A `ready` connection can be used to discover libraries."
)]
pub enum ConnectionStatus {
    Pending,
    Ready,
    Unavailable,
    Disabled,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "How Trakkin notices changes on its own. With neither, it only checks on request or when a webhook reports a change."
)]
pub struct ConnectionChecks {
    /// Follow libraries between scans while an automatic policy reads from them, if the provider can.
    pub follow: bool,
    #[serde(deserialize_with = "Option::deserialize")]
    /// Scan every library at these times. Use five cron fields in UTC: minute, hour, day of month, month and day of week.
    #[schema(required = true, example = "0 6 * * 1-5")]
    pub timer: Option<String>,
}

/// A connection with its settings and decrypted secrets.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StoredConnection {
    pub connection_id: Uuid,
    pub provider_id: String,
    pub status: ConnectionStatus,
    pub secret_revision: i64,
    pub settings: Vec<ConfigurationValue>,
    pub secrets: Vec<SecretValue>,
}

pub struct ConnectionDirectoryEntry {
    pub connection: Connection,
    pub icon: bool,
    pub provider_name: Option<String>,
    pub provider_icon: bool,
    pub discovery_error: Option<String>,
    pub retry_at: Option<OffsetDateTime>,
    pub libraries: Vec<ConnectionLibrary>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionLibrary {
    pub id: Uuid,
    pub included: bool,
    pub account_id: Uuid,
    pub account_display_name: String,
    pub display_name: String,
    pub icon: bool,
    pub kind: Term,
    pub availability: LibraryAvailability,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, sqlx::Type, ToSchema)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[schema(
    description = "Whether discovery can reach the library, temporarily cannot reach it, or no longer lists it."
)]
pub enum LibraryAvailability {
    Available,
    Unavailable,
    Removed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Counts of the local records and sessions tied to a connection before disconnection."
)]
pub struct ConnectionDeletionImpact {
    pub connection_id: Uuid,
    pub library_count: i64,
    pub discovery_count: i64,
    pub active_discovery_count: i64,
    pub authentication_session_count: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConnectionInspection {
    pub fields: Vec<ConfigurationField>,
    pub problems: Vec<FieldProblem>,
    pub authentication_methods: Vec<AuthenticationMethod>,
    pub settings: Vec<ConfigurationValue>,
    pub configured_secret_keys: Vec<String>,
}

/// The latest background discovery job for a connection. Its timestamps are Unix milliseconds.
#[derive(Clone, Debug, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDiscovery {
    pub id: Uuid,
    pub connection_id: Uuid,
    #[schema(value_type = String)]
    pub status: DiscoveryStatus,
    /// When true, no more status updates are expected for this job.
    pub terminal: bool,
    /// A cancellation request can precede the final status.
    pub cancel_requested: bool,
    pub error: Option<String>,
    #[serde(with = "time::serde::timestamp::milliseconds")]
    #[schema(value_type = i64)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    pub started_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    pub finished_at: Option<OffsetDateTime>,
    /// Next automatic connection attempt, in Unix milliseconds.
    #[serde(with = "time::serde::timestamp::milliseconds::option")]
    #[schema(value_type = Option<i64>)]
    pub retry_at: Option<OffsetDateTime>,
    #[serde(skip)]
    #[schema(ignore)]
    pub request_id: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum DiscoveryStatus {
    Queued,
    Running,
    Cancelling,
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Eq, PartialEq, FromRow)]
pub struct AuthenticationSession {
    pub id: Uuid,
    pub connection_id: Uuid,
    pub provider_authentication_id: String,
    pub method: String,
    pub active: bool,
    pub expires_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateConnection {
    pub user_id: Uuid,
    pub connection_id: Uuid,
    pub provider_id: String,
    pub display_name: String,
    pub settings: Vec<ConfigurationValue>,
    pub secrets: Vec<SecretValue>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconfigureConnection {
    pub connection_id: Uuid,
    pub settings: Vec<ConfigurationValue>,
    pub secret_patches: Vec<SecretPatch>,
}

#[derive(Default)]
pub struct LibrarySelection {
    pub library_ids: Vec<Uuid>,
    pub confirm_sync_impact: bool,
    pub scan: bool,
}

/// What a provider reported when it opened a connection.
#[derive(Clone, Debug, PartialEq)]
pub struct PublishConnection {
    pub connection_id: Uuid,
    pub expected_artifact: Option<Uuid>,
    pub discovery_id: Option<Uuid>,
    pub opened: OpenConnectionResult,
    pub discovered: DiscoverLibrariesResult,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StartAuthentication {
    pub authentication_id: Uuid,
    pub connection_id: Uuid,
    pub process_instance_id: String,
    pub method: String,
    pub values: Vec<ConfigurationValue>,
    pub expires_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContinueAuthentication {
    pub authentication_id: Uuid,
    pub connection_id: Uuid,
    pub values: Vec<ConfigurationValue>,
    pub expires_at: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SaveAuthentication {
    pub authentication_id: Uuid,
    pub connection_id: Uuid,
    pub expected_artifact: Option<Uuid>,
    pub method: String,
    pub progress: AuthenticationProgress,
    pub expires_at: OffsetDateTime,
}

impl StoredConnection {
    pub(crate) fn configuration(&self) -> ConnectionConfiguration<Secrets> {
        ConnectionConfiguration {
            settings: self.settings.clone(),
            credentials: self.credentials(),
        }
    }

    pub(crate) fn credentials(&self) -> Secrets {
        Secrets {
            revision: self.secret_revision,
            values: self.secrets.clone(),
        }
    }
}

impl From<control::LibraryAvailability> for LibraryAvailability {
    fn from(availability: control::LibraryAvailability) -> Self {
        match availability {
            control::LibraryAvailability::Available => Self::Available,
            control::LibraryAvailability::Unavailable => Self::Unavailable,
            control::LibraryAvailability::Removed => Self::Removed,
        }
    }
}

impl CreateConnection {
    pub(crate) fn validate(&self) -> Result<(), ApplicationError> {
        if self.provider_id.is_empty() || self.display_name.is_empty() {
            return Err(ApplicationError::invalid(
                "Choose a provider and enter a name for the connection.",
            ));
        }
        require_distinct_keys(self.settings.iter().map(|setting| &*setting.key))?;
        require_distinct_keys(self.secrets.iter().map(|secret| &*secret.key))
    }
}

impl ReconfigureConnection {
    pub(crate) fn validate(&self) -> Result<(), ApplicationError> {
        require_distinct_keys(self.settings.iter().map(|setting| &*setting.key))?;
        require_distinct_keys(self.secret_patches.iter().map(SecretPatch::key))
    }
}

fn require_distinct_keys<'a>(
    keys: impl IntoIterator<Item = &'a str>,
) -> Result<(), ApplicationError> {
    let mut seen = HashSet::new();
    if keys
        .into_iter()
        .all(|key| !key.is_empty() && seen.insert(key))
    {
        return Ok(());
    }
    Err(ApplicationError::invalid(
        "Name every connection setting and set it only once.",
    ))
}
