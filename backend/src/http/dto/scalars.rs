use serde::{Serialize, Serializer};
use utoipa::{PartialSchema, ToSchema, openapi::schema::ObjectBuilder};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Signed64(pub i64);

impl Serialize for Signed64 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl PartialSchema for Signed64 {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::String)
            .pattern(Some("^(0|-?[1-9][0-9]{0,18})$"))
            .description(Some(
                "Canonical base-10 integer string from -9223372036854775808 to 9223372036854775807.",
            ))
            .into()
    }
}

impl ToSchema for Signed64 {}

#[cfg(test)]
mod tests {
    use serde_json::{json, to_value};

    use super::*;

    #[test]
    fn wire_integers_keep_their_full_width() {
        for (value, encoded) in [
            (i64::MIN, "-9223372036854775808"),
            (i64::MAX, "9223372036854775807"),
        ] {
            assert_eq!(to_value(Signed64(value)).unwrap(), json!(encoded));
        }
    }
}
