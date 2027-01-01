use std::{fmt, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use trakkin_provider_sdk::common;
use utoipa::{PartialSchema, ToSchema, openapi::schema::ObjectBuilder};

const INTEGER_DESCRIPTION: &str =
    "Canonical base-10 integer string from -9223372036854775808 to 9223372036854775807.";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Signed64(pub i64);

#[derive(Clone, Eq, PartialEq)]
pub struct HexBytes(pub Vec<u8>);

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(transparent)]
#[schema(value_type = String, description = "JSON text carried as a string to preserve the original numeric precision.")]
pub struct OpaqueJson(String);

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
#[schema(
    description = "A typed configuration value. Send integers and Unix millisecond timestamps as decimal strings. Send bytes as lowercase hex."
)]
pub enum ConfigurationScalar {
    Boolean(bool),
    Integer(Signed64),
    Decimal(String),
    Text(String),
    Bytes(HexBytes),
    TimestampMilliseconds(Signed64),
}

impl Serialize for Signed64 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Signed64 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        match <i64>::from_str(&text) {
            Ok(value) if value.to_string() == text => Ok(Self(value)),
            _ => Err(de::Error::custom(INTEGER_DESCRIPTION)),
        }
    }
}

impl PartialSchema for Signed64 {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::String)
            .pattern(Some("^(0|-?[1-9][0-9]{0,18})$"))
            .description(Some(INTEGER_DESCRIPTION))
            .into()
    }
}

impl ToSchema for Signed64 {}

impl fmt::Debug for HexBytes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("HexBytes").finish_non_exhaustive()
    }
}

impl Serialize for HexBytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex::encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for HexBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.as_bytes().iter().any(u8::is_ascii_uppercase) {
            return Err(de::Error::custom("bytes must be lowercase hexadecimal"));
        }
        hex::decode(text)
            .map(Self)
            .map_err(|_| de::Error::custom("bytes must be pairs of hexadecimal digits"))
    }
}

impl PartialSchema for HexBytes {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::String)
            .pattern(Some("^([0-9a-f]{2})*$"))
            .description(Some(
                "Bytes encoded as lowercase hexadecimal, two digits per byte.",
            ))
            .into()
    }
}

impl ToSchema for HexBytes {}

impl From<Box<serde_json::value::RawValue>> for OpaqueJson {
    fn from(value: Box<serde_json::value::RawValue>) -> Self {
        Self(Box::<str>::from(value).into())
    }
}

impl From<ConfigurationScalar> for common::ScalarValue {
    fn from(value: ConfigurationScalar) -> Self {
        match value {
            ConfigurationScalar::Boolean(value) => Self::Boolean(value),
            ConfigurationScalar::Integer(value) => Self::Integer(value.0),
            ConfigurationScalar::Decimal(value) => Self::Decimal(value),
            ConfigurationScalar::Text(value) => Self::Text(value),
            ConfigurationScalar::Bytes(value) => Self::Bytes(value.0),
            ConfigurationScalar::TimestampMilliseconds(value) => {
                Self::TimestampMilliseconds(value.0)
            }
        }
    }
}

impl From<common::ScalarValue> for ConfigurationScalar {
    fn from(value: common::ScalarValue) -> Self {
        match value {
            common::ScalarValue::Boolean(value) => Self::Boolean(value),
            common::ScalarValue::Integer(value) => Self::Integer(Signed64(value)),
            common::ScalarValue::Decimal(value) => Self::Decimal(value),
            common::ScalarValue::Text(value) => Self::Text(value),
            common::ScalarValue::Bytes(value) => Self::Bytes(HexBytes(value)),
            common::ScalarValue::TimestampMilliseconds(value) => {
                Self::TimestampMilliseconds(Signed64(value))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json, to_value};

    use super::*;

    #[test]
    fn wire_integers_round_trip_at_full_width() {
        for (value, encoded) in [
            (i64::MIN, "-9223372036854775808"),
            (i64::MAX, "9223372036854775807"),
        ] {
            assert_eq!(to_value(Signed64(value)).unwrap(), json!(encoded));
            assert_eq!(from_value::<Signed64>(json!(encoded)).unwrap().0, value);
        }

        for invalid in [
            json!(0),
            json!("-0"),
            json!("+1"),
            json!("01"),
            json!("1e3"),
            json!("9223372036854775808"),
            json!("-9223372036854775809"),
        ] {
            assert!(from_value::<Signed64>(invalid).is_err());
        }
    }

    #[test]
    fn hex_wire_bytes_preserve_every_byte_and_reject_other_encodings() {
        let bytes = HexBytes((0..=255).collect());
        assert_eq!(
            from_value::<HexBytes>(to_value(&bytes).unwrap()).unwrap(),
            bytes
        );
        for invalid in [json!([0, 255]), json!("fff"), json!("FF"), json!("g0")] {
            assert!(from_value::<HexBytes>(invalid).is_err());
        }
    }
}
