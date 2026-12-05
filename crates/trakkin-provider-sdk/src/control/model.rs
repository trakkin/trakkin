pub use super::credentials::{Credentials, CredentialsError, Revision, Secrets};
pub use crate::common::{FailureKind, FieldProblem, Key, ScalarValue};
pub use wire::{AssetCapability, Term};

use std::time::Duration;

use semver::Version;
use sha2::{Digest, Sha256};

use super::{
    Failure,
    validation::ValidationError,
    wire::{self, secret_patch::Patch},
};
use crate::codec::Wire;

crate::codec::identity!(AssetCapability, Term);

macro_rules! record {
    ($(#[$attr:meta])* $name:ident { $($field:ident: $ty:ty => $codec:ident,)* }) => {
        #[derive(Clone, Eq, PartialEq)]
        $(#[$attr])*
        pub struct $name { $(pub $field: $ty,)* }

        crate::codec::record!($name, wire::$name { $($field: $codec,)* });
    };
}

crate::codec::protocol_enum! {
    wire::ConfigurationValueKind;
    #[derive(serde::Deserialize, serde::Serialize)]
    #[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
    #[serde(rename_all = "snake_case")]
    pub enum ConfigurationValueKind { Text, Integer, Decimal, Boolean, Timestamp, Bytes }
}

record! {
    #[derive(Debug)]
    ConfigurationOption {
        value: ScalarValue => message,
        display_name: String => same,
    }
}

record! {
    #[derive(Debug)]
    ConfigurationField {
        key: String => same,
        display_name: String => same,
        value_kind: ConfigurationValueKind => scalar,
        required: bool => same,
        secret: bool => same,
        options: Vec<ConfigurationOption> => many,
        default_value: Option<ScalarValue> => optional,
        placeholder: String => same,
        options_only: bool => same,
    }
}

record! {
    ConfigurationValue {
        key: String => same,
        value: ScalarValue => message,
    }
}

record! {
    SecretValue {
        key: String => same,
        value: Vec<u8> => same,
    }
}

#[derive(Clone, Eq, PartialEq)]
pub enum SecretPatch {
    Set { key: String, value: Vec<u8> },
    Remove { key: String },
}

#[derive(Clone, Debug, Default)]
pub struct ConnectionConfiguration<C = Credentials> {
    pub settings: Vec<ConfigurationValue>,
    pub credentials: C,
}

record! {
    #[derive(Debug)]
    AccountSnapshot {
        key: Key => message,
        display_name: String => same,
    }
}

record! {
    #[derive(Debug, serde::Deserialize, serde::Serialize)]
    #[serde(deny_unknown_fields)]
    BinaryAssetReference {
        key: Key => message,
        kind: Term => message,
    }
}

record! {
    #[derive(Debug)]
    OpenConnectionResult {
        accounts: Vec<AccountSnapshot> => many,
        artwork: Vec<BinaryAssetReference> => many,
    }
}

record! {
    #[derive(Debug)]
    AuthenticationMethod {
        key: String => same,
        display_name: String => same,
        interactions: Vec<Term> => many,
        fields: Vec<ConfigurationField> => many,
    }
}

#[derive(Clone, Debug)]
pub struct StartAuthenticationRequest<C = Credentials> {
    pub method: String,
    pub values: Vec<ConfigurationValue>,
    pub credentials: C,
}

#[derive(Clone, Debug)]
pub struct CancelAuthenticationRequest<C = Credentials> {
    pub authentication_id: String,
    pub credentials: C,
}

#[derive(Clone, Debug)]
pub struct ContinueAuthenticationRequest<C = Credentials> {
    pub authentication_id: String,
    pub values: Vec<ConfigurationValue>,
    pub credentials: C,
}

record! {
    #[derive(Default)]
    AuthenticationPrompt {
        message: String => same,
        verification_url: String => same,
        user_code: String => same,
        fields: Vec<ConfigurationField> => many,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticationProgress {
    pub authentication_id: String,
    pub state: AuthenticationState,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AuthenticationState {
    Waiting {
        prompt: Option<AuthenticationPrompt>,
        retry_after: Option<Duration>,
    },
    InputRequired {
        prompt: AuthenticationPrompt,
        retry_after: Option<Duration>,
    },
    Completed {
        accounts: Vec<AccountSnapshot>,
    },
    Cancelled,
    Expired,
    Unsupported,
}

crate::codec::protocol_enum! {
    wire::SourceAvailability;
    #[derive(serde::Deserialize, serde::Serialize)]
    #[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
    #[serde(rename_all = "snake_case")]
    pub enum SourceAvailability { Available, Unavailable, Removed }
}

record! {
    #[derive(Debug, Default)]
    SourceCapabilities {
        assets: Option<AssetCapability> => optional,
    }
}

record! {
    #[derive(Debug)]
    SourceSnapshot {
        key: Key => message,
        account_key: Key => message,
        display_name: String => same,
        kind: Term => message,
        availability: SourceAvailability => scalar,
        capabilities: SourceCapabilities => message,
        artwork: Vec<BinaryAssetReference> => many,
    }
}

record! {
    #[derive(Debug)]
    DiscoverSourcesResult {
        sources: Vec<SourceSnapshot> => many,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AssetOwner {
    Connection,
    Source(Key),
    Item { source: Key, entity: Key },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadAssetRequest {
    pub owner: AssetOwner,
    pub asset_key: Key,
    pub maximum_bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadAssetResult {
    pub content: Vec<u8>,
    pub content_type: String,
    pub cache_control: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Health {
    Ready,
    Degraded(Failure),
    NotReady(Failure),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Handshake {
    pub provider_id: String,
    pub provider_version: String,
    pub process_instance_id: String,
    pub protocol_version: Version,
}

impl ConfigurationField {
    pub fn new(
        key: impl Into<String>,
        display_name: impl Into<String>,
        value_kind: ConfigurationValueKind,
    ) -> Self {
        Self {
            key: key.into(),
            display_name: display_name.into(),
            value_kind,
            required: false,
            secret: false,
            options: Vec::new(),
            default_value: None,
            placeholder: String::new(),
            options_only: false,
        }
    }
}

impl SecretPatch {
    pub fn key(&self) -> &str {
        match self {
            Self::Set { key, .. } | Self::Remove { key } => key,
        }
    }
}

impl Wire for SecretPatch {
    type Proto = wire::SecretPatch;

    fn into_wire(self) -> Self::Proto {
        let (key, patch) = match self {
            Self::Set { key, value } => (key, Patch::Set(value)),
            Self::Remove { key } => (key, Patch::Remove(wire::RemoveSecret {})),
        };
        Self::Proto {
            key,
            patch: Some(patch),
        }
    }

    fn from_wire(value: Self::Proto) -> Result<Self, crate::common::Failure> {
        let key = value.key;
        Ok(match value.patch.ok_or_else(crate::codec::missing)? {
            Patch::Set(value) => Self::Set { key, value },
            Patch::Remove(_) => Self::Remove { key },
        })
    }
}

impl std::fmt::Debug for SecretPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Set { key, .. } => f
                .debug_struct("Set")
                .field("key", key)
                .finish_non_exhaustive(),
            Self::Remove { key } => f.debug_struct("Remove").field("key", key).finish(),
        }
    }
}

impl std::fmt::Debug for ConfigurationValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigurationValue")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretValue")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for AuthenticationPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthenticationPrompt")
            .finish_non_exhaustive()
    }
}

impl AuthenticationState {
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Waiting { .. } => "waiting",
            Self::InputRequired { .. } => "input_required",
            Self::Completed { .. } => "completed",
            Self::Cancelled => "cancelled",
            Self::Expired => "expired",
            Self::Unsupported => "unsupported",
        }
    }

    pub const fn is_active(&self) -> bool {
        matches!(self, Self::Waiting { .. } | Self::InputRequired { .. })
    }
}

impl DiscoverSourcesResult {
    pub fn validate_accounts(&self, account_keys: &[Key]) -> Result<(), ValidationError> {
        super::validation::source_accounts(
            account_keys,
            self.sources.iter().map(|source| &source.account_key),
        )
    }
}

impl ReadAssetResult {
    pub fn validate(
        &self,
        maximum_bytes: u64,
        allowed_content_types: &[impl AsRef<str>],
    ) -> Result<(), ValidationError> {
        super::validation::asset_content(
            &self.content,
            &self.content_type,
            &self.cache_control,
            maximum_bytes,
        )?;
        super::validation::asset_content_type(&self.content_type, allowed_content_types)
    }

    pub fn sha256_digest(&self) -> [u8; 32] {
        Sha256::digest(&self.content).into()
    }
}
