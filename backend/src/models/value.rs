pub use trakkin_provider_sdk::common::ScalarValue;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::ScalarValue;

    #[test]
    fn storage_values_round_trip_without_losing_precision_or_bytes() {
        for (value, document) in [
            (
                ScalarValue::Boolean(false),
                json!({"kind": "boolean", "value": false}),
            ),
            (
                ScalarValue::Integer(i64::MIN),
                json!({"kind": "integer", "value": i64::MIN}),
            ),
            (
                ScalarValue::Decimal("1.0000000000000000001".into()),
                json!({"kind": "decimal", "value": "1.0000000000000000001"}),
            ),
            (
                ScalarValue::Text(String::new()),
                json!({"kind": "text", "value": ""}),
            ),
            (
                ScalarValue::Bytes(vec![0, 128, 255]),
                json!({"kind": "bytes", "value": "0080ff"}),
            ),
            (
                ScalarValue::TimestampMilliseconds(-1),
                json!({"kind": "timestamp_milliseconds", "value": -1}),
            ),
        ] {
            assert_eq!(serde_json::to_value(&value).unwrap(), document);
            assert_eq!(
                serde_json::from_value::<ScalarValue>(document).unwrap(),
                value
            );
        }
    }

    #[test]
    fn storage_values_reject_unknown_kinds_and_malformed_payloads() {
        for document in [
            json!({"kind": "missing", "value": true}),
            json!({"kind": "boolean", "value": "false"}),
            json!({"kind": "integer", "value": 1.5}),
            json!({"kind": "bytes", "value": "not-hex"}),
            json!({"kind": "text"}),
        ] {
            assert!(serde_json::from_value::<ScalarValue>(document).is_err());
        }
    }
}
