pub use crate::wire::trakkin::common::v1::Key;

use super::Failure;

crate::codec::identity!(Key);

impl Key {
    pub fn new(namespace: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            value: value.into(),
        }
    }

    pub fn validate(&self) -> Result<(), Failure> {
        if self.namespace.is_empty()
            || self.namespace.len() > 128
            || self.value.is_empty()
            || self.value.len() > 4096
        {
            return Err(Failure::invalid("invalid native identity"));
        }
        Ok(())
    }
}
