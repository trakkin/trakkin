use std::collections::HashSet;

use semver::Version;

use super::{
    IMAGE_CONTENT_TYPES, Library, MAX_IMAGE_BYTES,
    codec::decode_duration,
    wire::{
        self, Account, AuthenticationMethod, AuthenticationProgress, AuthenticationStatus,
        ConfigurationField, ConfigurationValue, ConfigurationValueKind as Kind,
        ContinueAuthenticationRequest, DiscoverLibrariesResult, Image, LibraryAvailability,
        OpenConnectionResult, ReadImageRequest, SecretPatch, SecretValue,
        StartAuthenticationRequest, Term,
    },
};
use crate::{
    PROTOCOL_VERSION,
    common::{Key, ValidationError, key, require, text, unique},
    wire::trakkin::common::v1::{Scalar, scalar::Value},
};

pub(super) fn protocol_version(value: &str) -> Result<Version, ValidationError> {
    Version::parse(value)
        .ok()
        .filter(|version| version.major == PROTOCOL_VERSION.major)
        .ok_or(ValidationError::Invalid("protocol version"))
}

pub(super) fn configuration_fields(fields: &[ConfigurationField]) -> Result<(), ValidationError> {
    for field in fields {
        text(&field.key, "key of a configuration field")?;
        text(&field.display_name, "name of a configuration field")?;
        let kind = Kind::try_from(field.value_kind)
            .ok()
            .filter(|kind| *kind != Kind::Unspecified)
            .ok_or(ValidationError::Invalid("kind of a configuration field"))?;
        require(
            field
                .default_value
                .as_ref()
                .is_none_or(|value| has_kind(value, kind)),
            "default value of a configuration field",
        )?;
        for option in &field.options {
            text(&option.display_name, "name of a configuration option")?;
            let value = option
                .value
                .as_ref()
                .ok_or(ValidationError::Missing("value of a configuration option"))?;
            require(has_kind(value, kind), "value of a configuration option")?;
        }
    }
    unique(
        fields.iter().map(|field| &field.key),
        "key of a configuration field",
    )
}

pub(super) fn configuration_values(values: &[ConfigurationValue]) -> Result<(), ValidationError> {
    for value in values {
        text(&value.key, "configuration key")?;
        if value
            .value
            .as_ref()
            .is_none_or(|value| value.value.is_none())
        {
            return Err(ValidationError::Missing("configuration value"));
        }
    }
    unique(values.iter().map(|value| &value.key), "configuration key")
}

pub(super) fn secrets(revision: i64, secrets: &[SecretValue]) -> Result<(), ValidationError> {
    require(revision >= 0, "revision of the secrets")?;
    for secret in secrets {
        text(&secret.key, "key of a secret")?;
    }
    unique(secrets.iter().map(|secret| &secret.key), "key of a secret")
}

pub(super) fn secret_patches(patches: &[SecretPatch]) -> Result<(), ValidationError> {
    for patch in patches {
        text(&patch.key, "key of a secret")?;
        if patch.patch.is_none() {
            return Err(ValidationError::Missing("change to a secret"));
        }
    }
    unique(patches.iter().map(|patch| &patch.key), "key of a secret")
}

pub(super) fn authentication_methods(
    methods: &[AuthenticationMethod],
) -> Result<(), ValidationError> {
    for method in methods {
        text(&method.key, "key of a sign-in method")?;
        text(&method.display_name, "name of a sign-in method")?;
        for interaction in &method.interactions {
            term(interaction, "interaction of a sign-in method")?;
        }
        configuration_fields(&method.fields)?;
    }
    unique(
        methods.iter().map(|method| &method.key),
        "key of a sign-in method",
    )
}

pub(super) fn start_authentication_request(
    request: &StartAuthenticationRequest,
) -> Result<(), ValidationError> {
    text(&request.method, "sign-in method")?;
    configuration_values(&request.values)
}

pub(super) fn continue_authentication_request(
    request: &ContinueAuthenticationRequest,
) -> Result<(), ValidationError> {
    authentication_id(&request.authentication_id)?;
    configuration_values(&request.values)
}

pub(super) fn authentication_id(id: &str) -> Result<(), ValidationError> {
    text(id, "sign-in ID")
}

pub(super) fn authentication_progress(
    progress: &AuthenticationProgress,
    expected_id: Option<&str>,
) -> Result<(), ValidationError> {
    authentication_id(&progress.authentication_id)?;
    if expected_id.is_some_and(|id| id != progress.authentication_id) {
        return Err(ValidationError::Unexpected("sign-in ID"));
    }
    let status = AuthenticationStatus::try_from(progress.status)
        .map_err(|_| ValidationError::Invalid("sign-in status"))?;
    let active = match status {
        AuthenticationStatus::Unspecified => {
            return Err(ValidationError::Invalid("sign-in status"));
        }
        AuthenticationStatus::Waiting | AuthenticationStatus::InputRequired => true,
        AuthenticationStatus::Completed
        | AuthenticationStatus::Cancelled
        | AuthenticationStatus::Expired
        | AuthenticationStatus::Unsupported => false,
    };
    if !active && (progress.prompt.is_some() || progress.retry_after.is_some()) {
        return Err(ValidationError::Unexpected(
            "next step of a finished sign-in",
        ));
    }
    if status != AuthenticationStatus::Completed && !progress.accounts.is_empty() {
        return Err(ValidationError::Unexpected(
            "account of an unfinished sign-in",
        ));
    }
    if status == AuthenticationStatus::InputRequired && progress.prompt.is_none() {
        return Err(ValidationError::Missing("sign-in prompt"));
    }
    if let Some(prompt) = &progress.prompt {
        configuration_fields(&prompt.fields)?;
    }
    if let Some(delay) = &progress.retry_after {
        decode_duration(delay, "retry delay of a sign-in")?;
    }
    accounts(&progress.accounts)
}

pub(super) fn open_connection_result(result: &OpenConnectionResult) -> Result<(), ValidationError> {
    icon(result.icon.as_deref(), "icon of the connection")?;
    accounts(&result.accounts)
}

pub(super) fn discover_libraries_result(
    result: &DiscoverLibrariesResult,
) -> Result<(), ValidationError> {
    for library in &result.libraries {
        key(library.key.as_ref(), "key of a library")?;
        key(library.account_key.as_ref(), "account of a library")?;
        text(&library.display_name, "name of a library")?;
        icon(library.icon.as_deref(), "icon of a library")?;
        let kind = library
            .kind
            .as_ref()
            .ok_or(ValidationError::Missing("kind of a library"))?;
        term(kind, "kind of a library")?;
        require(
            library.availability() != LibraryAvailability::Unspecified,
            "availability of a library",
        )?;
    }
    unique(
        result.libraries.iter().map(|library| &library.key),
        "key of a library",
    )
}

pub(super) fn library_accounts(
    libraries: &[Library],
    account_keys: &[Key],
) -> Result<(), ValidationError> {
    let known = account_keys.iter().collect::<HashSet<_>>();
    if libraries
        .iter()
        .any(|library| !known.contains(&library.account_key))
    {
        return Err(ValidationError::UnknownAccount);
    }
    Ok(())
}

pub(super) fn image_request(request: &ReadImageRequest) -> Result<(), ValidationError> {
    use wire::read_image_request::Image;

    require(
        (1..=MAX_IMAGE_BYTES).contains(&request.maximum_bytes),
        "size limit of an image",
    )?;
    let (library, image_key) = match &request.image {
        Some(Image::ConnectionIcon(key)) => return text(key, "image key"),
        Some(Image::LibraryIcon(icon)) => (&icon.library, &icon.key),
        Some(Image::ItemArtwork(artwork)) => {
            text(&artwork.item, "item key")?;
            (&artwork.library, &artwork.key)
        }
        None => return Err(ValidationError::Missing("image")),
    };
    key(library.as_ref(), "library key")?;
    text(image_key, "image key")
}

pub(super) fn image(image: &Image, maximum_bytes: u64) -> Result<(), ValidationError> {
    if image.content.is_empty() {
        return Err(ValidationError::Empty("image"));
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

fn accounts(accounts: &[Account]) -> Result<(), ValidationError> {
    for account in accounts {
        key(account.key.as_ref(), "key of an account")?;
        text(&account.display_name, "name of an account")?;
    }
    unique(
        accounts.iter().map(|account| &account.key),
        "key of an account",
    )
}

fn icon(key: Option<&str>, name: &'static str) -> Result<(), ValidationError> {
    key.map_or(Ok(()), |key| text(key, name))
}

fn term(term: &Term, name: &'static str) -> Result<(), ValidationError> {
    text(&term.namespace, name)?;
    text(&term.name, name)
}

fn has_kind(value: &Scalar, kind: Kind) -> bool {
    matches!(
        (kind, &value.value),
        (Kind::Text, Some(Value::Text(_)))
            | (Kind::Integer, Some(Value::Integer(_)))
            | (Kind::Decimal, Some(Value::Decimal(_)))
            | (Kind::Boolean, Some(Value::Boolean(_)))
            | (Kind::Timestamp, Some(Value::TimestampMilliseconds(_)))
            | (Kind::Bytes, Some(Value::Bytes(_)))
    )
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
    fn icons_are_absent_or_have_a_key() {
        let mut result = OpenConnectionResult::default();
        assert_eq!(open_connection_result(&result), Ok(()));
        result.icon = Some("avatar".into());
        assert_eq!(open_connection_result(&result), Ok(()));
        result.icon = Some(String::new());
        assert_eq!(
            open_connection_result(&result),
            Err(ValidationError::Empty("icon of the connection"))
        );
    }
}
