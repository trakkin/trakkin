use serde::Serialize;
use time::OffsetDateTime;
use trakkin_provider_sdk::common::ScalarValue;

use crate::models::catalog::{Field, Item, ItemValue, Status};

#[derive(Default, Serialize)]
pub(super) struct Filters {
    attributes: Vec<Attribute>,
    status: Option<Status>,
    completed: Option<bool>,
    completions: Option<u32>,
    rating: Option<String>,
    started: Option<String>,
    finished: Option<String>,
}

#[derive(Serialize)]
struct Attribute {
    selector: String,
    label: String,
    content: String,
    amount: Option<String>,
}

impl From<&Item> for Filters {
    fn from(item: &Item) -> Self {
        let mut filters = Self::default();
        for (key, metadata) in &item.metadata {
            if key.is_empty() {
                continue;
            }
            let label = if metadata.label.is_empty() {
                key
            } else {
                &metadata.label
            };
            for value in &metadata.values {
                let (kind, content, numeric) = match value {
                    ScalarValue::Text(text) => ("text", text.clone(), false),
                    ScalarValue::Integer(number) => ("integer", number.to_string(), true),
                    ScalarValue::Decimal(number) => (
                        "decimal",
                        number.clone(),
                        rust_decimal::Decimal::from_str_exact(number).is_ok()
                            && !number.contains('_'),
                    ),
                    ScalarValue::Boolean(flag) => ("boolean", flag.to_string(), false),
                    ScalarValue::TimestampMilliseconds(time) => {
                        ("timestamp_milliseconds", time.to_string(), true)
                    }
                    ScalarValue::Bytes(bytes) => ("bytes", hex::encode(bytes), false),
                };
                let selector = format!("{kind}:{key}");
                if selector.len() <= 512 {
                    filters.attributes.push(Attribute {
                        selector,
                        label: label.clone(),
                        amount: numeric.then(|| content.clone()),
                        content,
                    });
                }
            }
        }
        for observation in item.state.iter().flat_map(|state| &state.fields) {
            let Some(value) = &observation.value else {
                continue;
            };
            match (&observation.field, value) {
                (Field::Progress { axis }, ItemValue::Count(count)) => {
                    let selector = format!("progress:{axis}");
                    if selector.len() <= 512 {
                        filters.attributes.push(Attribute {
                            selector,
                            label: axis.clone(),
                            content: count.to_string(),
                            amount: Some(count.to_string()),
                        });
                    }
                }
                (Field::Completed, ItemValue::Flag(flag)) => filters.completed = Some(*flag),
                (Field::Completions, ItemValue::Count(count)) => filters.completions = Some(*count),
                (Field::Status, ItemValue::Status(status)) => filters.status = Some(*status),
                (Field::Rating, ItemValue::Rating(rating)) => filters.rating = Some(rating.clone()),
                (Field::Started, value) => filters.started = date(value),
                (Field::Finished, value) => filters.finished = date(value),
                _ => (),
            }
        }
        filters
    }
}

fn date(value: &ItemValue) -> Option<String> {
    match value {
        ItemValue::Date(date) => Some(date.clone()),
        ItemValue::Instant(ms) => OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000))
            .ok()
            .map(|time| time.date().to_string()),
        _ => None,
    }
}
