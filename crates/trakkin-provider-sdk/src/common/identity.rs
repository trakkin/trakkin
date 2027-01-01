pub use crate::wire::trakkin::common::v1::Key;

use super::{MAX_KEY_BYTES, ValidationError};

const MAX_NAMESPACE_BYTES: usize = 128;

crate::codec::identity!(Key);

impl Key {
    pub fn new(namespace: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            value: value.into(),
        }
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        if self.namespace.is_empty() || self.value.is_empty() {
            return Err(ValidationError::Empty("key"));
        }
        if self.namespace.len() > MAX_NAMESPACE_BYTES || self.value.len() > MAX_KEY_BYTES {
            return Err(ValidationError::Invalid("key"));
        }
        Ok(())
    }
}
