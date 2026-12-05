use std::collections::HashSet;

use semver::Version;
use sha2::{Digest, Sha256};

use super::{common_wire, wire::*};
use crate::{
    PROTOCOL_VERSION,
    wire::trakkin::common::v1::{Key, Scalar, scalar},
};

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ValidationError {
    #[error("{0} is missing")]
    Missing(&'static str),
    #[error("{0} must not be empty")]
    Empty(&'static str),
    #[error("{0} is invalid")]
    Invalid(&'static str),
    #[error("provider error response contains successful payload data")]
    ErrorWithPayload,
    #[error("asset content length {actual} exceeds maximum {maximum}")]
    AssetTooLarge { actual: usize, maximum: u64 },
    #[error("asset full length does not match returned content")]
    AssetLengthMismatch,
    #[error("asset content type is not allowed")]
    AssetContentType,
    #[error("asset SHA-256 hash is invalid")]
    AssetHash,
    #[error("duplicate {0}")]
    Duplicate(&'static str),
    #[error("source refers to an account not returned by the open connection")]
    UnknownAccount,
}

pub(super) fn protocol_version(value: &str) -> Result<Version, ValidationError> {
    Version::parse(value)
        .ok()
        .filter(|version| version.major == PROTOCOL_VERSION.major)
        .ok_or(ValidationError::Invalid("provider protocol version"))
}

pub(super) fn key(key: &Key, field: &'static str) -> Result<(), ValidationError> {
    key.validate().map_err(|_| ValidationError::Invalid(field))
}

pub(super) fn term(term: &Term, field: &'static str) -> Result<(), ValidationError> {
    non_empty_text(&term.namespace, field)?;
    non_empty_text(&term.name, field)
}

pub(super) fn source_capabilities(
    capabilities: &SourceCapabilities,
) -> Result<(), ValidationError> {
    if let Some(assets) = &capabilities.assets {
        if assets.maximum_bytes == 0 {
            return Err(ValidationError::Invalid("asset maximum bytes"));
        }
        let mut content_types = HashSet::new();
        for content_type in &assets.content_types {
            non_empty_text(content_type, "asset content type")?;
            if !content_types.insert(content_type) {
                return Err(ValidationError::Duplicate("asset content type"));
            }
        }
    }
    Ok(())
}

pub(super) fn authentication_progress(
    progress: &AuthenticationProgress,
) -> Result<(), ValidationError> {
    non_empty_text(&progress.authentication_id, "authentication ID")?;
    let status = AuthenticationStatus::try_from(progress.status)
        .map_err(|_| ValidationError::Invalid("authentication status"))?;
    match status {
        AuthenticationStatus::Waiting | AuthenticationStatus::InputRequired => {
            if !progress.accounts.is_empty() {
                return Err(ValidationError::Invalid("pending authentication payload"));
            }
            if status == AuthenticationStatus::InputRequired && progress.prompt.is_none() {
                return Err(ValidationError::Missing("authentication prompt"));
            }
            if let Some(prompt) = &progress.prompt {
                configuration_fields(&prompt.fields)?;
            }
            if let Some(delay) = &progress.retry_after {
                super::codec::decode_duration(delay, "authentication retry delay")?;
            }
            Ok(())
        }
        AuthenticationStatus::Completed
        | AuthenticationStatus::Cancelled
        | AuthenticationStatus::Expired
        | AuthenticationStatus::Unsupported => {
            if progress.prompt.is_some() || progress.retry_after.is_some() {
                return Err(ValidationError::Invalid("terminal authentication payload"));
            }
            if status == AuthenticationStatus::Completed {
                account_snapshots(&progress.accounts)
            } else if !progress.accounts.is_empty() {
                Err(ValidationError::Invalid("terminal authentication payload"))
            } else {
                Ok(())
            }
        }
        AuthenticationStatus::Unspecified => Err(ValidationError::Invalid("authentication status")),
    }
}

pub(super) fn configuration_values(values: &[ConfigurationValue]) -> Result<(), ValidationError> {
    let mut keys = HashSet::new();
    for value in values {
        non_empty_text(&value.key, "configuration key")?;
        if !keys.insert(&value.key) {
            return Err(ValidationError::Duplicate("configuration key"));
        }
        if value
            .value
            .as_ref()
            .and_then(|value| value.value.as_ref())
            .is_none()
        {
            return Err(ValidationError::Missing("configuration value"));
        }
    }
    Ok(())
}

pub(super) fn secrets(revision: i64, secrets: &[SecretValue]) -> Result<(), ValidationError> {
    if revision < 0 {
        return Err(ValidationError::Invalid("secret revision"));
    }
    let mut keys = HashSet::new();
    for secret in secrets {
        non_empty_text(&secret.key, "secret key")?;
        if !keys.insert(&secret.key) {
            return Err(ValidationError::Duplicate("secret key"));
        }
    }
    Ok(())
}

pub(super) fn configuration_fields(fields: &[ConfigurationField]) -> Result<(), ValidationError> {
    let mut keys = HashSet::new();
    for field in fields {
        non_empty_text(&field.key, "configuration field key")?;
        if !keys.insert(&field.key) {
            return Err(ValidationError::Duplicate("configuration field key"));
        }
        non_empty_text(&field.display_name, "configuration field display name")?;
        use ConfigurationValueKind as Kind;
        use scalar::Value;
        let kind = Kind::try_from(field.value_kind)
            .ok()
            .filter(|kind| *kind != Kind::Unspecified)
            .ok_or(ValidationError::Invalid("configuration field value kind"))?;
        let matches_kind = |value: &Scalar| {
            matches!(
                (kind, &value.value),
                (Kind::Text, Some(Value::Text(_)))
                    | (Kind::Integer, Some(Value::Integer(_)))
                    | (Kind::Decimal, Some(Value::Decimal(_)))
                    | (Kind::Boolean, Some(Value::Boolean(_)))
                    | (Kind::Timestamp, Some(Value::TimestampMilliseconds(_)))
                    | (Kind::Bytes, Some(Value::Bytes(_)))
            )
        };
        if field
            .default_value
            .as_ref()
            .is_some_and(|value| !matches_kind(value))
        {
            return Err(ValidationError::Invalid(
                "configuration field default value",
            ));
        }
        for option in &field.options {
            non_empty_text(&option.display_name, "configuration option display name")?;
            if !option.value.as_ref().is_some_and(matches_kind) {
                return Err(ValidationError::Invalid("configuration option value"));
            }
        }
    }
    Ok(())
}

pub(super) fn authentication_methods(
    methods: &[AuthenticationMethod],
) -> Result<(), ValidationError> {
    let mut keys = HashSet::new();
    for method in methods {
        non_empty_text(&method.key, "authentication method key")?;
        if !keys.insert(&method.key) {
            return Err(ValidationError::Duplicate("authentication method key"));
        }
        non_empty_text(&method.display_name, "authentication method display name")?;
        for interaction in &method.interactions {
            term(interaction, "authentication method interaction")?;
        }
        configuration_fields(&method.fields)?;
    }
    Ok(())
}

pub(super) fn secret_patches(patches: &[SecretPatch]) -> Result<(), ValidationError> {
    let mut keys = HashSet::new();
    for patch in patches {
        non_empty_text(&patch.key, "secret patch key")?;
        if patch.patch.is_none() {
            return Err(ValidationError::Missing("secret patch action"));
        }
        if !keys.insert(&patch.key) {
            return Err(ValidationError::Duplicate("secret patch key"));
        }
    }
    Ok(())
}

pub(super) fn field_problems(
    problems: &[common_wire::FieldProblem],
) -> Result<(), ValidationError> {
    for problem in problems {
        crate::common::validate_field_problem(&problem.path, &problem.code, &problem.message)
            .map_err(|_| ValidationError::Invalid("field problem"))?;
    }
    Ok(())
}

pub(super) fn open_connection_result(result: &OpenConnectionResult) -> Result<(), ValidationError> {
    artwork(&result.artwork)?;
    account_snapshots(&result.accounts)
}

fn account_snapshots(accounts: &[AccountSnapshot]) -> Result<(), ValidationError> {
    let mut account_keys = HashSet::new();
    for account in accounts {
        account_snapshot(account)?;
        if !account_keys.insert(account.key.as_ref().expect("validated key")) {
            return Err(ValidationError::Duplicate("account key"));
        }
    }
    Ok(())
}

pub(super) fn discover_sources_result(
    result: &DiscoverSourcesResult,
) -> Result<(), ValidationError> {
    let mut source_keys = HashSet::new();
    for source in &result.sources {
        source_snapshot(source)?;
        if !source_keys.insert(source.key.as_ref().expect("validated source key")) {
            return Err(ValidationError::Duplicate("source key"));
        }
    }
    Ok(())
}

pub(super) fn source_accounts<'a>(
    account_keys: &[Key],
    source_accounts: impl IntoIterator<Item = &'a Key>,
) -> Result<(), ValidationError> {
    let accounts = account_keys.iter().collect::<HashSet<_>>();
    for account in source_accounts {
        if !accounts.contains(account) {
            return Err(ValidationError::UnknownAccount);
        }
    }
    Ok(())
}

pub(super) fn asset_result(
    result: &ReadAssetResult,
    maximum_bytes: u64,
    allowed_content_types: &[String],
) -> Result<(), ValidationError> {
    asset_content(
        &result.content,
        &result.content_type,
        &result.cache_control,
        maximum_bytes,
    )?;
    if result.full_length != result.content.len() as u64 {
        return Err(ValidationError::AssetLengthMismatch);
    }
    asset_content_type(&result.content_type, allowed_content_types)?;
    let hash = result
        .hash
        .as_ref()
        .ok_or(ValidationError::Missing("asset hash"))?;
    let algorithm = hash
        .algorithm
        .as_ref()
        .ok_or(ValidationError::Missing("asset hash algorithm"))?;
    if algorithm.namespace != "trakkin" || algorithm.name != "sha256" {
        return Err(ValidationError::AssetHash);
    }
    if hash.digest.as_slice() != Sha256::digest(&result.content).as_slice() {
        return Err(ValidationError::AssetHash);
    }
    Ok(())
}

pub(super) fn asset_content_type(
    content_type: &str,
    allowed_content_types: &[impl AsRef<str>],
) -> Result<(), ValidationError> {
    if !allowed_content_types
        .iter()
        .any(|allowed| allowed.as_ref() == content_type)
    {
        return Err(ValidationError::AssetContentType);
    }
    Ok(())
}

pub(super) fn asset_content(
    content: &[u8],
    content_type: &str,
    cache_control: &str,
    maximum_bytes: u64,
) -> Result<(), ValidationError> {
    if content.is_empty() {
        return Err(ValidationError::Empty("asset content"));
    }
    if content.len() as u64 > maximum_bytes {
        return Err(ValidationError::AssetTooLarge {
            actual: content.len(),
            maximum: maximum_bytes,
        });
    }
    non_empty_text(content_type, "asset content type")?;
    if content_type.len() > 256 {
        return Err(ValidationError::AssetContentType);
    }
    if cache_control.is_empty()
        || cache_control.len() > 1024
        || !cache_control.is_ascii()
        || cache_control.chars().any(char::is_control)
    {
        return Err(ValidationError::Invalid("asset cache control"));
    }
    Ok(())
}

fn account_snapshot(account: &AccountSnapshot) -> Result<(), ValidationError> {
    key(
        account
            .key
            .as_ref()
            .ok_or(ValidationError::Missing("account key"))?,
        "account key",
    )?;
    non_empty_text(&account.display_name, "account display name")
}

fn source_snapshot(source: &SourceSnapshot) -> Result<(), ValidationError> {
    artwork(&source.artwork)?;
    key(
        source
            .key
            .as_ref()
            .ok_or(ValidationError::Missing("source key"))?,
        "source key",
    )?;
    key(
        source
            .account_key
            .as_ref()
            .ok_or(ValidationError::Missing("source account key"))?,
        "source account key",
    )?;
    non_empty_text(&source.display_name, "source display name")?;
    match SourceAvailability::try_from(source.availability) {
        Ok(
            SourceAvailability::Available
            | SourceAvailability::Unavailable
            | SourceAvailability::Removed,
        ) => (),
        _ => return Err(ValidationError::Invalid("source availability")),
    }
    term(
        source
            .kind
            .as_ref()
            .ok_or(ValidationError::Missing("source kind"))?,
        "source kind",
    )?;
    source_capabilities(
        source
            .capabilities
            .as_ref()
            .ok_or(ValidationError::Missing("source capabilities"))?,
    )
}

pub(super) fn artwork(assets: &[BinaryAssetReference]) -> Result<(), ValidationError> {
    if assets.len() > 32 {
        return Err(ValidationError::Invalid("artwork count"));
    }
    let mut keys = HashSet::new();
    for asset in assets {
        let asset_key = asset
            .key
            .as_ref()
            .ok_or(ValidationError::Missing("artwork key"))?;
        key(asset_key, "artwork key")?;
        term(
            asset
                .kind
                .as_ref()
                .ok_or(ValidationError::Missing("artwork kind"))?,
            "artwork kind",
        )?;
        if !keys.insert(asset_key) {
            return Err(ValidationError::Duplicate("artwork key"));
        }
    }
    Ok(())
}

pub(super) fn asset_request(request: &ReadAssetRequest) -> Result<(), ValidationError> {
    if !(1..=super::MAXIMUM_ASSET_BYTES).contains(&request.maximum_bytes) {
        return Err(ValidationError::Invalid("asset request bounds"));
    }
    if request.entity_key.is_some() && request.source_key.is_none() {
        return Err(ValidationError::Invalid("item artwork requires a source"));
    }
    for value in [&request.source_key, &request.entity_key]
        .into_iter()
        .flatten()
    {
        key(value, "asset owner key")?;
    }
    key(
        request
            .asset_key
            .as_ref()
            .ok_or(ValidationError::Missing("asset key"))?,
        "asset key",
    )
}

pub(super) fn non_empty_text(value: &str, field: &'static str) -> Result<(), ValidationError> {
    if value.is_empty() {
        Err(ValidationError::Empty(field))
    } else if value.chars().any(char::is_control) {
        Err(ValidationError::Invalid(field))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peers_only_need_to_share_a_major_protocol_version() {
        for version in ["1.0.0", "1.7.0"] {
            assert_eq!(protocol_version(version).unwrap().to_string(), version);
        }
        for version in ["", "1", "2.0.0"] {
            assert!(protocol_version(version).is_err(), "{version}");
        }
    }

    #[test]
    fn artwork_owner_shapes_preserve_opaque_text_keys_and_reject_unscoped_items() {
        let key = Key {
            namespace: "opaque".into(),
            value: "opaque:\0:日本語".into(),
        };
        let mut request = ReadAssetRequest {
            source_key: None,
            entity_key: None,
            asset_key: Some(key.clone()),
            maximum_bytes: 1024,
        };
        assert!(asset_request(&request).is_ok());
        request.entity_key = Some(key.clone());
        assert!(asset_request(&request).is_err());
        request.source_key = Some(key);
        assert!(asset_request(&request).is_ok());
        request.entity_key = None;
        assert!(asset_request(&request).is_ok());
    }
}
