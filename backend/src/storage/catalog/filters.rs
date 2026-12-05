mod attributes;
mod operands;
mod references;

use std::sync::LazyLock;

use rust_decimal::Decimal;
use serde::Serialize;
use serde_json::Value;
use sift_query::{
    FieldId, FilterOnly, Operator, PredicateNode, QueryHardLimits, QueryLimits, QueryPolicy,
    ScalarValue, SearchEntity, UserQuery, ValueType,
};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{CatalogStore, Error};
use crate::models::catalog::Status;
use CatalogItemFields as Fields;

pub(super) const MAX_PAGE_SIZE: u32 = 100;

pub(super) static POLICY: LazyLock<QueryPolicy> = LazyLock::new(|| {
    let page_with_lookahead = MAX_PAGE_SIZE + 1;
    let limits = QueryLimits::default().with_max_page_size(page_with_lookahead);
    let policy =
        QueryPolicy::with_hard_limits(Default::default(), limits.clone(), QueryHardLimits(limits))
            .expect("valid catalog query policy");
    let policy = references::register(policy);
    attributes::register(policy).with_raw_param_filter(operands::CatalogOperands)
});

#[derive(SearchEntity)]
#[search_entity(
    from = "catalog_scope",
    stable_order = "sort_order:asc,key:asc",
    max_page_size = 101
)]
#[allow(dead_code)]
pub(super) struct CatalogItem {
    #[search_field(filterable = false)]
    document: Value,
    #[search_field(name = "hasChildren")]
    has_children: bool,
    #[sqlx(skip)]
    #[search_field(filterable = false)]
    source_id: FilterOnly<Uuid>,
    #[sqlx(skip)]
    #[search_field(sortable, filterable = false)]
    sort_order: FilterOnly<Vec<i64>>,

    #[sqlx(skip)]
    #[search_field(operators = [Eq, Ne, Contain, OrLike, InList, NotIn])]
    title: FilterOnly<String>,
    #[sqlx(skip)]
    #[search_field(column = "item_key", sortable, operators = [Eq, Ne, Contain, OrLike, InList, NotIn])]
    key: FilterOnly<String>,
    #[sqlx(skip)]
    #[search_field(name = "parentKey", operators = [Eq, Ne, Contain, OrLike, InList, NotIn, IsNull, NotNull])]
    parent_key: FilterOnly<String>,
    #[sqlx(skip)]
    #[search_field(
        column = "NULLIF(item_references, ARRAY[]::text[])",
        operators = [IsNull, NotNull],
        custom_operators = ["refIs", "refIsNot", "refContains", "refMatches", "refIn", "refNotIn"]
    )]
    reference: FilterOnly<Vec<String>>,

    #[sqlx(skip)]
    #[search_field(operators = [Eq, Ne, InList, NotIn, IsNull, NotNull])]
    status: FilterOnly<String>,
    #[sqlx(skip)]
    #[search_field(operators = [Eq, Ne, IsNull, NotNull])]
    completed: FilterOnly<bool>,
    #[sqlx(skip)]
    #[search_field(operators = [Eq, Ne, Ge, Le, Between, InList, NotIn, IsNull, NotNull])]
    completions: FilterOnly<i64>,
    #[sqlx(skip)]
    #[search_field(operators = [Eq, Ne, Gt, Ge, Lt, Le, Between, InList, NotIn, IsNull, NotNull])]
    rating: FilterOnly<Decimal>,
    #[sqlx(skip)]
    #[search_field(operators = [Eq, Ne, Ge, Le, Between, InList, NotIn, IsNull, NotNull])]
    started: FilterOnly<String>,
    #[sqlx(skip)]
    #[search_field(operators = [Eq, Ne, Ge, Le, Between, InList, NotIn, IsNull, NotNull])]
    finished: FilterOnly<String>,

    #[sqlx(skip)]
    #[search_field(
        column = "attributes",
        operators = [NotNull],
        custom_operators = [
            "exact", "notExact", "contains", "matches", "oneOf", "notOneOf",
            "equals", "notEquals", "minimum", "maximum", "range", "numbers", "notNumbers", "present", "missing"
        ]
    )]
    attribute: FilterOnly<Value>,
}

#[derive(Clone, Copy, Serialize, ToSchema)]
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
#[serde(rename_all = "camelCase")]
#[schema(
    description = "How many operands the operator takes, excluding the field selector. A pair supplies both bounds of a range."
)]
pub enum FilterArity {
    None,
    One,
    Pair,
    List,
}

#[derive(Serialize, ToSchema)]
#[schema(
    description = "An operation supported by a field. Use `name` as the value of the field's `-op` parameter."
)]
pub struct FilterOperator {
    pub name: &'static str,
    pub label: &'static str,
    pub arity: FilterArity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<&'static str>,
}

#[derive(Serialize, ToSchema)]
#[schema(description = "Display the option label and send its `value` in the filter.")]
pub struct FilterOption {
    pub value: String,
    pub label: &'static str,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A filter supported by this library. Use `name` as the query key and `label` for display."
)]
pub struct CatalogFilter {
    pub group: FilterGroup,
    pub name: &'static str,
    #[doc = "If present, send this as the first value before the operator's operands."]
    pub selector: Option<String>,
    pub label: String,
    pub value_type: FilterType,
    #[doc = "Operations accepted for this field."]
    pub operators: Vec<FilterOperator>,
    #[doc = "Suggested values with labels for display."]
    pub options: Vec<FilterOption>,
}

impl CatalogStore {
    pub async fn filters(&self, user_id: Uuid, source: Uuid) -> Result<Vec<CatalogFilter>, Error> {
        self.owns(user_id, source).await?;
        let attributes: Vec<(String, String)> = sqlx::query_as(
            r#"
SELECT field.selector, min(field.label) AS label
FROM catalog_items
CROSS JOIN LATERAL unnest(attributes) field
WHERE source_id = $1 AND tracked AND removed_at IS NULL
GROUP BY field.selector
ORDER BY field.selector
LIMIT 512
"#,
        )
        .bind(source)
        .fetch_all(&self.0)
        .await?;
        let mut fields = builtins();
        fields.extend(
            attributes
                .into_iter()
                .filter_map(|(selector, label)| attributes::describe(selector, label)),
        );
        Ok(fields)
    }
}

impl FilterType {
    fn options(self) -> Vec<FilterOption> {
        match self {
            Self::Boolean => vec![
                FilterOption {
                    value: true.to_string(),
                    label: "Yes",
                },
                FilterOption {
                    value: false.to_string(),
                    label: "No",
                },
            ],
            _ => vec![],
        }
    }
}

impl From<Operator> for FilterArity {
    fn from(operator: Operator) -> Self {
        match operator {
            Operator::IsNull | Operator::NotNull => Self::None,
            Operator::Between => Self::Pair,
            Operator::InList | Operator::NotIn => Self::List,
            _ => Self::One,
        }
    }
}

impl FilterOperator {
    fn builtin(op: Operator, value_type: FilterType) -> Self {
        use Operator::*;
        let label = match op {
            Eq => "is",
            Ne => "is not",
            Contain => "contains",
            OrLike => "matches",
            Gt => "greater than",
            Ge if value_type == FilterType::Date => "on or after",
            Ge => "at least",
            Lt => "less than",
            Le if value_type == FilterType::Date => "on or before",
            Le => "at most",
            Between => "between",
            InList => "is one of",
            NotIn => "is not one of",
            IsNull => "is missing",
            NotNull => "is present",
            _ => unreachable!("missing catalog operator: {op:?}"),
        };
        Self {
            name: op.short_name(),
            label,
            arity: op.into(),
            hint: match op {
                OrLike => Some(
                    r"Use abc* for a prefix or *abc for a suffix. * matches any text, ? matches one character. Use \* or \? for literal symbols.",
                ),
                InList | NotIn if value_type == FilterType::Text => {
                    Some(r"Separate values with commas. Use \, for a literal comma.")
                }
                _ => None,
            },
        }
    }
}

fn builtin(id: FieldId, group: FilterGroup, label: &str) -> CatalogFilter {
    let field = CatalogItem::META.field(id).expect("declared catalog field");
    let value_type = match field.value_type {
        ValueType::Bool => FilterType::Boolean,
        ValueType::I64 => FilterType::Integer,
        ValueType::Decimal => FilterType::Decimal,
        _ if is_date(id) => FilterType::Date,
        _ => FilterType::Text,
    };
    let mut operators = Vec::new();
    if id == Fields::REFERENCE.id() {
        operators.extend(references::operators());
    }
    operators.extend(
        field
            .operators
            .0
            .iter()
            .map(|&op| FilterOperator::builtin(op, value_type)),
    );
    let options = if id == Fields::STATUS.id() {
        status_options()
    } else {
        value_type.options()
    };
    CatalogFilter {
        name: field.public_name,
        group,
        label: label.into(),
        selector: None,
        value_type,
        operators,
        options,
    }
}

fn builtins() -> Vec<CatalogFilter> {
    use FilterGroup::{Catalog, Identifiers, Tracking};
    vec![
        builtin(Fields::TITLE.id(), Catalog, "Title"),
        builtin(Fields::HAS_CHILDREN.id(), Catalog, "Has children"),
        builtin(Fields::KEY.id(), Identifiers, "Item key"),
        builtin(Fields::PARENT_KEY.id(), Identifiers, "Parent key"),
        builtin(Fields::REFERENCE.id(), Identifiers, "Reference"),
        builtin(Fields::STATUS.id(), Tracking, "Status"),
        builtin(Fields::COMPLETED.id(), Tracking, "Completed"),
        builtin(Fields::COMPLETIONS.id(), Tracking, "Completions"),
        builtin(Fields::RATING.id(), Tracking, "Rating"),
        builtin(Fields::STARTED.id(), Tracking, "Start date"),
        builtin(Fields::FINISHED.id(), Tracking, "Finish date"),
    ]
}

fn status_options() -> Vec<FilterOption> {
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
    .map(|(status, label)| FilterOption {
        value: serde_json::json!(status)
            .as_str()
            .expect("status serializes as a string")
            .into(),
        label,
    })
    .collect()
}

fn is_date(id: FieldId) -> bool {
    id == Fields::STARTED.id() || id == Fields::FINISHED.id()
}

pub(super) fn validate(query: &UserQuery<CatalogItem>) -> Result<(), Error> {
    for node in query.predicate().nodes() {
        let PredicateNode::Condition(condition) = node else {
            continue;
        };
        match condition.operator {
            Operator::OrLike if condition.values.len() != 1 => {
                return Err(Error::Invalid("expected a single wildcard pattern".into()));
            }
            Operator::InList | Operator::NotIn
                if condition
                    .values
                    .iter()
                    .any(|v| matches!(v, ScalarValue::Text(text) if text.trim().is_empty())) =>
            {
                return Err(Error::Invalid("expected nonempty list values".into()));
            }
            _ => (),
        }
        if condition.field == Fields::ATTRIBUTE.id() {
            attributes::validate(condition.operator, &condition.values)?;
        } else if is_date(condition.field) {
            for value in &condition.values {
                if let ScalarValue::Text(date) = value {
                    time::Date::parse(
                        date,
                        time::macros::format_description!("[year]-[month]-[day]"),
                    )
                    .map_err(|_| Error::Invalid("expected a date in YYYY-MM-DD format".into()))?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use sift_query::{ParamParser, RawParams};

    use super::*;

    #[test]
    fn every_static_filter_is_advertised_once() {
        let fields = builtins();
        let advertised: BTreeSet<_> = fields.iter().map(|field| field.name).collect();
        let expected: BTreeSet<_> = CatalogItem::META
            .fields
            .iter()
            .filter(|field| field.filterable && field.id != Fields::ATTRIBUTE.id())
            .map(|field| field.public_name)
            .collect();
        assert_eq!(advertised.len(), fields.len());
        assert_eq!(advertised, expected);
    }

    #[test]
    fn progress_is_tracking_not_integer_metadata() {
        let progress = attributes::describe("progress:chapter".into(), "chapter".into()).unwrap();
        let metadata = attributes::describe("integer:chapter".into(), "chapter".into()).unwrap();
        assert!(matches!(progress.group, FilterGroup::Tracking));
        assert_eq!(progress.label, "Progress (chapter)");
        assert!(matches!(metadata.group, FilterGroup::Metadata));
        assert_eq!(metadata.label, "chapter");
    }

    #[test]
    fn every_advertised_operator_accepts_its_declared_inputs() {
        let mut fields = builtins();
        for kind in [
            "integer",
            "decimal",
            "boolean",
            "timestamp_milliseconds",
            "text",
            "bytes",
            "progress",
        ] {
            fields.push(attributes::describe(format!("{kind}:sample"), "Sample".into()).unwrap());
        }
        let parser = ParamParser::new(&POLICY).unwrap();
        for field in fields {
            let sample = match field.value_type {
                FilterType::Boolean => "false",
                FilterType::Date => "2024-02-29",
                FilterType::Text => "active",
                FilterType::Bytes => "ff",
                _ => "42",
            };
            for op in field.operators {
                let count = match op.arity {
                    FilterArity::None => 0,
                    FilterArity::One => 1,
                    FilterArity::Pair => 2,
                    FilterArity::List => 3,
                };
                let values = field
                    .selector
                    .as_deref()
                    .into_iter()
                    .chain(std::iter::repeat_n(sample, count));
                let entries = values
                    .map(|v| (field.name.to_owned(), v.to_owned()))
                    .chain([(format!("{}-op", field.name), op.name.to_owned())]);
                let params = RawParams::from_entries(entries, POLICY.limits()).unwrap();
                let query = parser.parse::<CatalogItem>(&params).unwrap();
                validate(&query).unwrap();
            }
        }
    }
}
