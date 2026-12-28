pub use crate::wire::trakkin::common::v1::scalar::Value as ScalarValue;

impl From<ScalarValue> for crate::wire::trakkin::common::v1::Scalar {
    fn from(value: ScalarValue) -> Self {
        Self { value: Some(value) }
    }
}

impl TryFrom<crate::wire::trakkin::common::v1::Scalar> for ScalarValue {
    type Error = super::Failure;

    fn try_from(value: crate::wire::trakkin::common::v1::Scalar) -> Result<Self, Self::Error> {
        value
            .value
            .ok_or_else(|| super::Failure::invalid("missing scalar value"))
    }
}

impl crate::codec::Wire for ScalarValue {
    type Proto = crate::wire::trakkin::common::v1::Scalar;

    fn into_wire(self) -> Self::Proto {
        self.into()
    }

    fn from_wire(value: Self::Proto) -> Result<Self, super::Failure> {
        value.try_into()
    }
}

pub(crate) mod hex_bytes {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&hex::encode(value))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        let value = String::deserialize(deserializer)?;
        hex::decode(value).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use prost::Message;

    use super::*;
    use crate::wire::trakkin::common::v1::Scalar;

    #[test]
    fn scalars_preserve_presence_precision_and_bytes_in_protobuf_and_json() {
        for (value, json) in [
            (
                ScalarValue::Boolean(false),
                serde_json::json!({"kind":"boolean","value":false}),
            ),
            (
                ScalarValue::Integer(i64::MIN),
                serde_json::json!({"kind":"integer","value":i64::MIN}),
            ),
            (
                ScalarValue::Decimal("1.0000000000000000001".into()),
                serde_json::json!({"kind":"decimal","value":"1.0000000000000000001"}),
            ),
            (
                ScalarValue::Text(String::new()),
                serde_json::json!({"kind":"text","value":""}),
            ),
            (
                ScalarValue::Bytes(vec![0, 128, 255]),
                serde_json::json!({"kind":"bytes","value":"0080ff"}),
            ),
            (
                ScalarValue::TimestampMilliseconds(-1),
                serde_json::json!({"kind":"timestamp_milliseconds","value":-1}),
            ),
        ] {
            let message = Scalar::from(value.clone());
            let decoded = Scalar::decode(message.encode_to_vec().as_slice()).unwrap();
            assert_eq!(ScalarValue::try_from(decoded).unwrap(), value);
            assert_eq!(serde_json::to_value(&value).unwrap(), json);
            assert_eq!(serde_json::from_value::<ScalarValue>(json).unwrap(), value);
        }
        assert!(ScalarValue::try_from(Scalar::default()).is_err());
        assert!(
            serde_json::from_value::<ScalarValue>(
                serde_json::json!({"kind":"bytes","value":"invalid"})
            )
            .is_err()
        );
    }
}
