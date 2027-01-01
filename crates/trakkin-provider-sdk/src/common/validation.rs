use std::{collections::HashSet, hash::Hash};

use super::{Failure, FailureKind, Key};

pub(crate) const MAX_KEY_BYTES: usize = 4096;

/// Names what is wrong with a message. The names are the ends of sentences for people.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ValidationError {
    #[error("The {0} is missing.")]
    Missing(&'static str),
    #[error("The {0} is empty.")]
    Empty(&'static str),
    #[error("The {0} is invalid.")]
    Invalid(&'static str),
    #[error("The {0} is used more than once.")]
    Duplicate(&'static str),
    #[error("The {0} doesn't belong to this request.")]
    Unexpected(&'static str),
    #[error("The image has {actual} bytes, more than the limit of {maximum}.")]
    ImageTooLarge { actual: usize, maximum: u64 },
    #[error("The image isn't a JPEG, PNG, WebP or GIF.")]
    ImageContentType,
    #[error("The library belongs to an account that the connection didn't return.")]
    UnknownAccount,
}

impl From<ValidationError> for Failure {
    fn from(error: ValidationError) -> Self {
        Self::new(FailureKind::InvalidData, error.to_string())
    }
}

pub(crate) fn checked<T>(
    value: T,
    validate: impl FnOnce(&T) -> Result<(), ValidationError>,
) -> Result<T, ValidationError> {
    validate(&value)?;
    Ok(value)
}

pub(crate) fn require(valid: bool, name: &'static str) -> Result<(), ValidationError> {
    valid.then_some(()).ok_or(ValidationError::Invalid(name))
}

pub(crate) fn text(value: &str, name: &'static str) -> Result<(), ValidationError> {
    if value.is_empty() {
        Err(ValidationError::Empty(name))
    } else if value.chars().any(char::is_control) {
        Err(ValidationError::Invalid(name))
    } else {
        Ok(())
    }
}

pub(crate) fn key<'a>(
    key: Option<&'a Key>,
    name: &'static str,
) -> Result<&'a Key, ValidationError> {
    let key = key.ok_or(ValidationError::Missing(name))?;
    key.validate().map_err(|_| ValidationError::Invalid(name))?;
    Ok(key)
}

pub(crate) fn unique<T: Eq + Hash>(
    values: impl IntoIterator<Item = T>,
    name: &'static str,
) -> Result<(), ValidationError> {
    let mut seen = HashSet::new();
    if values.into_iter().all(|value| seen.insert(value)) {
        Ok(())
    } else {
        Err(ValidationError::Duplicate(name))
    }
}
