use std::collections::HashSet;

use semver::Version;

use super::{common_wire, wire::*};
use crate::{
    PROTOCOL_VERSION,
    wire::trakkin::common::v1::{Key, Scalar, scalar},
};

const IMAGE_CONTENT_TYPES: [&str; 4] = ["image/jpeg", "image/png", "image/webp", "image/gif"];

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
    #[error("image has {actual} bytes, more than the maximum of {maximum}")]
    ImageTooLarge { actual: usize, maximum: u64 },
    #[error("image is not a JPEG, PNG, WebP or GIF")]
    ImageContentType,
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
    icon(result.icon.as_deref(), "connection icon")?;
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

pub(super) fn image(image: &Image, maximum_bytes: u64) -> Result<(), ValidationError> {
    if image.content.is_empty() {
        return Err(ValidationError::Empty("image content"));
    }
    if image.content.len() as u64 > maximum_bytes {
        return Err(ValidationError::ImageTooLarge {
            actual: image.content.len(),
            maximum: maximum_bytes,
        });
    }
    if !IMAGE_CONTENT_TYPES.contains(&image.content_type.as_str()) {
        return Err(ValidationError::ImageContentType);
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
    icon(source.icon.as_deref(), "source icon")?;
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
    )
}

pub(super) fn image_request(request: &ReadImageRequest) -> Result<(), ValidationError> {
    use read_image_request::Image;
    if !(1..=super::MAXIMUM_IMAGE_BYTES).contains(&request.maximum_bytes) {
        return Err(ValidationError::Invalid("image request bounds"));
    }
    let (source, image_key) = match &request.image {
        Some(Image::ConnectionIcon(key)) => return non_empty_text(key, "image key"),
        Some(Image::SourceIcon(icon)) => (&icon.source, &icon.key),
        Some(Image::ItemArtwork(artwork)) => {
            non_empty_text(&artwork.item, "item key")?;
            (&artwork.source, &artwork.key)
        }
        None => return Err(ValidationError::Missing("image")),
    };
    key(
        source
            .as_ref()
            .ok_or(ValidationError::Missing("source key"))?,
        "source key",
    )?;
    non_empty_text(image_key, "image key")
}

fn icon(icon: Option<&str>, field: &'static str) -> Result<(), ValidationError> {
    icon.map_or(Ok(()), |key| non_empty_text(key, field))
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
    fn images_are_small_enough_and_in_a_known_format() {
        let valid = Image {
            content: vec![0, 128, 255],
            content_type: "image/png".into(),
        };
        assert_eq!(image(&valid, 3), Ok(()));
        assert_eq!(
            image(&valid, 2),
            Err(ValidationError::ImageTooLarge {
                actual: 3,
                maximum: 2
            })
        );
        assert_eq!(
            image(
                &Image {
                    content: Vec::new(),
                    ..valid.clone()
                },
                3
            ),
            Err(ValidationError::Empty("image content"))
        );
        assert_eq!(
            image(
                &Image {
                    content_type: "image/svg+xml".into(),
                    ..valid
                },
                3
            ),
            Err(ValidationError::ImageContentType)
        );
    }

    #[test]
    fn icons_are_absent_or_have_a_key() {
        let mut result = OpenConnectionResult::default();
        assert_eq!(open_connection_result(&result), Ok(()));
        result.icon = Some("avatar".into());
        assert_eq!(open_connection_result(&result), Ok(()));
        result.icon = Some(String::new());
        assert_eq!(
            open_connection_result(&result),
            Err(ValidationError::Empty("connection icon"))
        );
    }
}
