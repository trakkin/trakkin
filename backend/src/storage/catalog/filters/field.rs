use rust_decimal::Decimal;
use serde::Serialize;
use time::{Date, macros::format_description};
use utoipa::ToSchema;

use super::operator::{FilterOperator, Operator};
use crate::{models::catalog::Status, storage::catalog::search::HAS_CHILDREN};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Where to show a field in the filter picker. This does not affect matching."
)]
pub enum FilterGroup {
    Catalog,
    Identifiers,
    Tracking,
    Metadata,
}

#[derive(Clone, Copy, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The value format accepted by a filter. Timestamps are Unix milliseconds and bytes use hexadecimal."
)]
pub enum FilterType {
    Text,
    Integer,
    Decimal,
    Boolean,
    Date,
    Timestamp,
    Bytes,
}

#[derive(Serialize, ToSchema)]
#[schema(description = "Display the option label and send its `value` in the filter.")]
pub struct FilterOption {
    pub value: String,
    pub label: &'static str,
}

pub(super) enum Target {
    Title,
    Column(&'static str),
    References,
    Attribute(String),
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A filter supported by this library. Use `name` in the filter and `label` for display."
)]
pub struct CatalogFilter {
    pub group: FilterGroup,
    pub name: String,
    pub label: String,
    pub value_type: FilterType,
    #[doc = "Operations accepted for this field."]
    pub operators: Vec<FilterOperator>,
    #[doc = "The accepted values with labels for display. Empty when the field takes any value of its type."]
    pub options: Vec<FilterOption>,
    #[serde(skip)]
    pub(super) target: Target,
}

impl CatalogFilter {
    fn new(
        group: FilterGroup,
        name: &str,
        label: &str,
        value_type: FilterType,
        target: Target,
    ) -> Self {
        let field = Self {
            group,
            name: name.into(),
            label: label.into(),
            value_type,
            operators: Operator::supported(value_type)
                .iter()
                .map(|operator| operator.describe(value_type))
                .collect(),
            options: Vec::new(),
            target,
        };
        match value_type {
            FilterType::Boolean => field.choices([("true".into(), "Yes"), ("false".into(), "No")]),
            _ => field,
        }
    }

    fn choices(mut self, options: impl IntoIterator<Item = (String, &'static str)>) -> Self {
        self.options = options
            .into_iter()
            .map(|(value, label)| FilterOption { value, label })
            .collect();
        self.operators
            .retain(|operator| !matches!(operator.name, Operator::Contains | Operator::Matches));
        self
    }

    fn optional(mut self) -> Self {
        self.operators.extend(
            [Operator::Missing, Operator::Present]
                .map(|operator| operator.describe(self.value_type)),
        );
        self
    }

    pub(super) fn builtins() -> Vec<Self> {
        use FilterGroup::{Catalog, Identifiers, Tracking};
        use FilterType::{Boolean, Date, Decimal, Integer, Text};
        use Target::{Column, References, Title};

        vec![
            Self::new(Catalog, "title", "Title", Text, Title),
            Self::new(
                Catalog,
                "hasChildren",
                "Has children",
                Boolean,
                Column(HAS_CHILDREN),
            ),
            Self::new(
                Identifiers,
                "key",
                "Item key",
                Text,
                Column("media.item_key"),
            ),
            Self::new(
                Identifiers,
                "parentKey",
                "Parent key",
                Text,
                Column("media.parent_key"),
            )
            .optional(),
            Self::new(Identifiers, "reference", "Reference", Text, References).optional(),
            Self::new(Tracking, "status", "Status", Text, Column("media.status"))
                .choices(statuses())
                .optional(),
            Self::new(
                Tracking,
                "completed",
                "Completed",
                Boolean,
                Column("media.completed"),
            )
            .optional(),
            Self::new(
                Tracking,
                "completions",
                "Completions",
                Integer,
                Column("media.completions"),
            )
            .optional(),
            Self::new(
                Tracking,
                "rating",
                "Rating",
                Decimal,
                Column("media.rating"),
            )
            .optional(),
            Self::new(
                Tracking,
                "started",
                "Start date",
                Date,
                Column("media.started"),
            )
            .optional(),
            Self::new(
                Tracking,
                "finished",
                "Finish date",
                Date,
                Column("media.finished"),
            )
            .optional(),
        ]
    }

    pub(super) fn attribute(selector: &str, label: &str) -> Option<Self> {
        let (kind, key) = selector.split_once(':')?;
        if key.is_empty() {
            return None;
        }
        let target = Target::Attribute(selector.into());
        if kind == "progress" {
            let label = format!("Progress ({label})");
            let field = Self::new(
                FilterGroup::Tracking,
                selector,
                &label,
                FilterType::Integer,
                target,
            );
            return Some(field.optional());
        }
        let value_type = match kind {
            "text" => FilterType::Text,
            "integer" => FilterType::Integer,
            "decimal" => FilterType::Decimal,
            "boolean" => FilterType::Boolean,
            "timestamp_milliseconds" => FilterType::Timestamp,
            "bytes" => FilterType::Bytes,
            _ => return None,
        };
        Some(Self::new(FilterGroup::Metadata, selector, label, value_type, target).optional())
    }

    pub(super) fn find(name: &str) -> Option<Self> {
        Self::builtins()
            .into_iter()
            .find(|field| field.name == name)
            .or_else(|| Self::attribute(name, name))
    }

    pub(super) fn supports(&self, operator: Operator) -> bool {
        self.operators.iter().any(|item| item.name == operator)
    }

    pub(super) fn accepts(&self, value: &str) -> bool {
        if value.trim().is_empty() || value.contains('\0') {
            return false;
        }
        if !self.options.is_empty() {
            return self.options.iter().any(|option| option.value == value);
        }
        match self.value_type {
            FilterType::Integer | FilterType::Timestamp => value.parse::<i64>().is_ok(),
            FilterType::Decimal => !value.contains('_') && Decimal::from_str_exact(value).is_ok(),
            FilterType::Date => {
                Date::parse(value, format_description!("[year]-[month]-[day]")).is_ok()
            }
            FilterType::Bytes => hex::decode(value).is_ok(),
            FilterType::Text | FilterType::Boolean => true,
        }
    }
}

fn statuses() -> impl Iterator<Item = (String, &'static str)> {
    use Status::*;
    [
        (Planning, "Planning"),
        (Active, "Active"),
        (Paused, "Paused"),
        (Dropped, "Dropped"),
        (Completed, "Completed"),
        (Repeating, "Repeating"),
    ]
    .into_iter()
    .map(|(status, label)| {
        let value = serde_json::json!(status)
            .as_str()
            .expect("status serializes as a string")
            .into();
        (value, label)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_tracking_not_integer_metadata() {
        let progress = CatalogFilter::attribute("progress:chapter", "chapter").unwrap();
        let metadata = CatalogFilter::attribute("integer:chapter", "chapter").unwrap();
        assert_eq!(progress.group, FilterGroup::Tracking);
        assert_eq!(progress.label, "Progress (chapter)");
        assert_eq!(metadata.group, FilterGroup::Metadata);
        assert_eq!(metadata.label, "chapter");
    }
}
