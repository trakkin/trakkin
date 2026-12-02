use serde_json::{Value, json};
use trakkin_provider_sdk::control::model::SourceCapabilities;

use super::ConnectionPersistenceError;
use crate::models::value::ScalarValue;

pub(super) fn encode_value(value: ScalarValue) -> Value {
    serde_json::to_value(value).expect("scalar value serialization is infallible")
}

pub(super) fn decode_value(value: Value) -> Result<ScalarValue, ConnectionPersistenceError> {
    serde_json::from_value(value).map_err(|_| ConnectionPersistenceError::InvalidSettingValue)
}

pub(super) fn encode_source_capabilities(capabilities: &SourceCapabilities) -> Value {
    json!({"assets":capabilities.assets.as_ref().map(|assets|json!({"maximumBytes":assets.maximum_bytes,"contentTypes":assets.content_types}))})
}
