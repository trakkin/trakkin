use serde::{Deserialize, Serialize};
use trakkin_provider_sdk::common::ScalarValue;
use utoipa::ToSchema;

use super::scalars::{HexBytes, Signed64};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "camelCase",
    deny_unknown_fields
)]
#[schema(
    description = "A typed configuration value. Send integers and Unix millisecond timestamps as decimal strings. Send bytes as lowercase hex."
)]
pub enum ScalarValueDto {
    Boolean(bool),
    Integer(Signed64),
    Decimal(String),
    Text(String),
    Bytes(HexBytes),
    TimestampMilliseconds(Signed64),
}

impl From<ScalarValueDto> for ScalarValue {
    fn from(value: ScalarValueDto) -> Self {
        match value {
            ScalarValueDto::Boolean(value) => Self::Boolean(value),
            ScalarValueDto::Integer(value) => Self::Integer(value.0),
            ScalarValueDto::Decimal(value) => Self::Decimal(value),
            ScalarValueDto::Text(value) => Self::Text(value),
            ScalarValueDto::Bytes(value) => Self::Bytes(value.0),
            ScalarValueDto::TimestampMilliseconds(value) => Self::TimestampMilliseconds(value.0),
        }
    }
}

impl From<ScalarValue> for ScalarValueDto {
    fn from(value: ScalarValue) -> Self {
        match value {
            ScalarValue::Boolean(value) => Self::Boolean(value),
            ScalarValue::Integer(value) => Self::Integer(Signed64(value)),
            ScalarValue::Decimal(value) => Self::Decimal(value),
            ScalarValue::Text(value) => Self::Text(value),
            ScalarValue::Bytes(value) => Self::Bytes(HexBytes(value)),
            ScalarValue::TimestampMilliseconds(value) => {
                Self::TimestampMilliseconds(Signed64(value))
            }
        }
    }
}
