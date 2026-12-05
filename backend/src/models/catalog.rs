mod event;
mod item;

pub use event::*;
pub use item::*;

use thiserror::Error;

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct ProviderItemKey {
    namespace: String,
    value: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct BinaryAssetKey {
    namespace: String,
    value: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq, Error)]
pub enum AcquisitionValueError {
    #[error("namespace must not be empty")]
    EmptyNamespace,
    #[error("value must not be empty")]
    EmptyValue,
}

impl ProviderItemKey {
    pub fn new(
        namespace: impl Into<String>,
        value: impl Into<Vec<u8>>,
    ) -> Result<Self, AcquisitionValueError> {
        let namespace = namespace.into();
        let value = value.into();
        validate_namespaced_value(&namespace, &value)?;
        Ok(Self { namespace, value })
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn value(&self) -> &[u8] {
        &self.value
    }
}

impl BinaryAssetKey {
    pub fn new(
        namespace: impl Into<String>,
        value: impl Into<Vec<u8>>,
    ) -> Result<Self, AcquisitionValueError> {
        let namespace = namespace.into();
        let value = value.into();
        validate_namespaced_value(&namespace, &value)?;
        Ok(Self { namespace, value })
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn value(&self) -> &[u8] {
        &self.value
    }
}

fn validate_namespaced_value(namespace: &str, value: &[u8]) -> Result<(), AcquisitionValueError> {
    if namespace.is_empty() {
        return Err(AcquisitionValueError::EmptyNamespace);
    }
    if value.is_empty() {
        return Err(AcquisitionValueError::EmptyValue);
    }
    Ok(())
}
