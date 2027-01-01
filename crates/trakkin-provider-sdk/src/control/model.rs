pub use super::wire::Term;
pub use crate::common::{
    Failure, FailureKind, FailureRetryAdvice, FieldProblem, Key, Result, ScalarValue,
};

use std::{fmt, time::Duration};

use semver::Version;

use super::{
    Credentials, validation,
    wire::{self, secret_patch::Patch},
};
use crate::{
    codec::{Wire, missing},
    common::ValidationError,
};

crate::codec::identity!(Term);

crate::codec::protocol_enum! {
    wire::ConfigurationValueKind;

    #[derive(serde::Deserialize, serde::Serialize)]
    #[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
    #[serde(rename_all = "snake_case")]
    pub enum ConfigurationValueKind {
        Text,
        Integer,
        Decimal,
        Boolean,
        Timestamp,
        Bytes,
    }
}

crate::codec::model! {
    wire::ConfigurationOption;

    #[derive(Debug)]
    pub struct ConfigurationOption {
        pub value: ScalarValue => message,
        pub display_name: String => same,
    }
}

crate::codec::model! {
    wire::ConfigurationField;

    #[derive(Debug)]
    pub struct ConfigurationField {
        pub key: String => same,
        pub display_name: String => same,
        pub value_kind: ConfigurationValueKind => scalar,
        pub required: bool => same,
        pub secret: bool => same,
        pub options: Vec<ConfigurationOption> => many,
        pub options_only: bool => same,
        pub default_value: Option<ScalarValue> => optional,
        pub placeholder: String => same,
    }
}

crate::codec::model! {
    wire::ConfigurationValue;

    pub struct ConfigurationValue {
        pub key: String => same,
        pub value: ScalarValue => message,
    }
}

crate::codec::model! {
    wire::SecretValue;

    pub struct SecretValue {
        pub key: String => same,
        pub value: Vec<u8> => same,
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

crate::codec::model! {
    wire::Account;

    #[derive(Debug)]
    pub struct Account {
        pub key: Key => message,
        pub display_name: String => same,
    }
}

crate::codec::model! {
    wire::OpenConnectionResult;

    #[derive(Debug)]
    pub struct OpenConnectionResult {
        pub accounts: Vec<Account> => many,
        pub icon: Option<String> => same,
    }
}

crate::codec::model! {
    wire::AuthenticationMethod;

    #[derive(Debug)]
    pub struct AuthenticationMethod {
        pub key: String => same,
        pub display_name: String => same,
        pub interactions: Vec<Term> => many,
        pub fields: Vec<ConfigurationField> => many,
    }
}

#[derive(Clone, Debug)]
pub struct StartAuthenticationRequest<C = Credentials> {
    pub method: String,
    pub values: Vec<ConfigurationValue>,
    pub credentials: C,
}

#[derive(Clone, Debug)]
pub struct ContinueAuthenticationRequest<C = Credentials> {
    pub authentication_id: String,
    pub values: Vec<ConfigurationValue>,
    pub credentials: C,
}

#[derive(Clone, Debug)]
pub struct CancelAuthenticationRequest<C = Credentials> {
    pub authentication_id: String,
    pub credentials: C,
}

crate::codec::model! {
    wire::AuthenticationPrompt;

    #[derive(Default)]
    pub struct AuthenticationPrompt {
        pub message: String => same,
        pub verification_url: String => same,
        pub user_code: String => same,
        pub fields: Vec<ConfigurationField> => many,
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
        accounts: Vec<Account>,
    },
    Cancelled,
    Expired,
    Unsupported,
}

crate::codec::protocol_enum! {
    wire::LibraryAvailability;

    #[derive(serde::Deserialize, serde::Serialize)]
    #[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
    #[serde(rename_all = "snake_case")]
    pub enum LibraryAvailability {
        Available,
        Unavailable,
        Removed,
    }
}

crate::codec::model! {
    wire::Library;

    #[derive(Debug)]
    pub struct Library {
        pub key: Key => message,
        pub account_key: Key => message,
        pub display_name: String => same,
        pub icon: Option<String> => same,
        pub kind: Term => message,
        pub availability: LibraryAvailability => scalar,
    }
}

crate::codec::model! {
    wire::DiscoverLibrariesResult;

    #[derive(Debug)]
    pub struct DiscoverLibrariesResult {
        pub libraries: Vec<Library> => many,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImageReference {
    ConnectionIcon(String),
    LibraryIcon {
        library: Key,
        key: String,
    },
    ItemArtwork {
        library: Key,
        item: String,
        key: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadImageRequest {
    pub image: ImageReference,
    pub maximum_bytes: u64,
}

crate::codec::model! {
    wire::Image;

    #[derive(Debug)]
    pub struct Image {
        pub content: Vec<u8> => same,
        pub content_type: String => same,
    }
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

impl ConfigurationValue {
    pub fn text(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: ScalarValue::Text(text.into()),
        }
    }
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
            options_only: false,
            default_value: None,
            placeholder: String::new(),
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

impl DiscoverLibrariesResult {
    pub fn validate_accounts(
        &self,
        account_keys: &[Key],
    ) -> std::result::Result<(), ValidationError> {
        validation::library_accounts(&self.libraries, account_keys)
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

    fn from_wire(value: Self::Proto) -> std::result::Result<Self, ValidationError> {
        let key = value.key;
        Ok(match value.patch.ok_or_else(missing)? {
            Patch::Set(value) => Self::Set { key, value },
            Patch::Remove(_) => Self::Remove { key },
        })
    }
}

impl fmt::Debug for SecretPatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Set { key, .. } => f
                .debug_struct("Set")
                .field("key", key)
                .finish_non_exhaustive(),
            Self::Remove { key } => f.debug_struct("Remove").field("key", key).finish(),
        }
    }
}

impl fmt::Debug for ConfigurationValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigurationValue")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretValue")
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AuthenticationPrompt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthenticationPrompt")
            .finish_non_exhaustive()
    }
}
