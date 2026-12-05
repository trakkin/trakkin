use sift_query::{CustomOperator, Operator, QueryPolicy, ScalarValue, ValueType};

use super::{CatalogFilter, Error, FilterArity, FilterGroup, FilterOperator, FilterType};

const NUMERIC: &[FilterType] = &[
    FilterType::Integer,
    FilterType::Decimal,
    FilterType::Timestamp,
];

const EXACT: &[FilterType] = &[FilterType::Text, FilterType::Boolean, FilterType::Bytes];

const COMPARISONS: &[Comparison] = &[
    Comparison {
        name: "exact",
        operator: Operator::Eq,
        types: EXACT,
        sql: "EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = {0} AND lower(content) = lower({1}))",
    },
    Comparison {
        name: "notExact",
        operator: Operator::Ne,
        types: EXACT,
        sql: "(SELECT bool_and(lower(content) <> lower({1})) FROM unnest({field}) WHERE selector = {0})",
    },
    Comparison {
        name: "contains",
        operator: Operator::Contain,
        types: &[FilterType::Text],
        sql: "EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = {0} AND strpos(lower(content), lower({1})) > 0)",
    },
    Comparison {
        name: "matches",
        operator: Operator::OrLike,
        types: &[FilterType::Text],
        sql: "EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = {0} AND content ILIKE {1})",
    },
    Comparison {
        name: "oneOf",
        operator: Operator::InList,
        types: &[FilterType::Text, FilterType::Bytes],
        sql: "EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = ({0})[1] AND lower(content) IN (SELECT lower(v) FROM unnest(({0})[2:]) v))",
    },
    Comparison {
        name: "notOneOf",
        operator: Operator::NotIn,
        types: &[FilterType::Text, FilterType::Bytes],
        sql: "(SELECT bool_and(lower(content) NOT IN (SELECT lower(v) FROM unnest(({0})[2:]) v)) FROM unnest({field}) WHERE selector = ({0})[1])",
    },
    Comparison {
        name: "equals",
        operator: Operator::Eq,
        types: NUMERIC,
        sql: "EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = {0} AND amount = {1}::numeric)",
    },
    Comparison {
        name: "notEquals",
        operator: Operator::Ne,
        types: NUMERIC,
        sql: "(SELECT bool_and(amount <> {1}::numeric) FROM unnest({field}) WHERE selector = {0})",
    },
    Comparison {
        name: "minimum",
        operator: Operator::Ge,
        types: NUMERIC,
        sql: "EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = {0} AND amount >= {1}::numeric)",
    },
    Comparison {
        name: "maximum",
        operator: Operator::Le,
        types: NUMERIC,
        sql: "EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = {0} AND amount <= {1}::numeric)",
    },
    Comparison {
        name: "range",
        operator: Operator::Between,
        types: NUMERIC,
        sql: "EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = {0} AND amount BETWEEN {1}::numeric AND {2}::numeric)",
    },
    Comparison {
        name: "numbers",
        operator: Operator::InList,
        types: NUMERIC,
        sql: "EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = ({0})[1] AND amount = ANY((({0})[2:])::numeric[]))",
    },
    Comparison {
        name: "notNumbers",
        operator: Operator::NotIn,
        types: NUMERIC,
        sql: "(SELECT bool_and(amount <> ALL((({0})[2:])::numeric[])) FROM unnest({field}) WHERE selector = ({0})[1])",
    },
    Comparison {
        name: "present",
        operator: Operator::NotNull,
        types: &[],
        sql: "EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = {0})",
    },
    Comparison {
        name: "missing",
        operator: Operator::IsNull,
        types: &[],
        sql: "NOT EXISTS (SELECT 1 FROM unnest({field}) WHERE selector = {0})",
    },
];

enum Attribute {
    Progress,
    Metadata(FilterType),
}

struct Comparison {
    name: &'static str,
    operator: Operator,
    types: &'static [FilterType],
    sql: &'static str,
}

impl Attribute {
    fn parse(selector: &str) -> Option<Self> {
        let (kind, key) = selector.split_once(':')?;
        if key.is_empty() || selector.len() > 512 {
            return None;
        }
        Some(match kind {
            "progress" => Self::Progress,
            "text" => Self::Metadata(FilterType::Text),
            "integer" => Self::Metadata(FilterType::Integer),
            "decimal" => Self::Metadata(FilterType::Decimal),
            "boolean" => Self::Metadata(FilterType::Boolean),
            "timestamp_milliseconds" => Self::Metadata(FilterType::Timestamp),
            "bytes" => Self::Metadata(FilterType::Bytes),
            _ => return None,
        })
    }

    fn value_type(&self) -> FilterType {
        match self {
            Self::Progress => FilterType::Integer,
            Self::Metadata(value_type) => *value_type,
        }
    }

    fn accepts(&self, text: &str) -> bool {
        match self {
            Self::Progress => text.parse::<u32>().is_ok(),
            Self::Metadata(FilterType::Integer | FilterType::Timestamp) => {
                text.parse::<i64>().is_ok()
            }
            Self::Metadata(FilterType::Decimal) => {
                !text.contains('_') && rust_decimal::Decimal::from_str_exact(text).is_ok()
            }
            Self::Metadata(FilterType::Boolean) => text.parse::<bool>().is_ok(),
            Self::Metadata(FilterType::Bytes) => hex::decode(text).is_ok(),
            Self::Metadata(FilterType::Text) => true,
            Self::Metadata(FilterType::Date) => false,
        }
    }
}

impl Comparison {
    fn supports(&self, value_type: FilterType) -> bool {
        self.types.is_empty() || self.types.contains(&value_type)
    }

    fn describe(&self, value_type: FilterType) -> FilterOperator {
        FilterOperator {
            name: self.name,
            ..FilterOperator::builtin(self.operator, value_type)
        }
    }

    fn register(&self, policy: QueryPolicy) -> QueryPolicy {
        let (arity_with_selector, input) = match FilterArity::from(self.operator) {
            FilterArity::None => (1, ValueType::Text),
            FilterArity::One => (2, ValueType::Text),
            FilterArity::Pair => (3, ValueType::Text),
            FilterArity::List => (1, ValueType::ArrayText),
        };
        let query = CustomOperator::typed(
            self.name,
            self.sql,
            arity_with_selector,
            ValueType::Json,
            input,
        )
        .expect("valid attribute operator");
        policy
            .with_custom_operator(query, input)
            .expect("unique attribute operator")
    }
}

pub(super) fn operator(name: &str) -> Option<Operator> {
    COMPARISONS
        .iter()
        .find(|op| op.name == name)
        .map(|op| op.operator)
}

pub(super) fn register(mut policy: QueryPolicy) -> QueryPolicy {
    for comparison in COMPARISONS {
        policy = comparison.register(policy);
    }
    policy
}

pub(super) fn describe(selector: String, label: String) -> Option<CatalogFilter> {
    let attribute = Attribute::parse(&selector)?;
    let value_type = attribute.value_type();
    let (group, label) = match attribute {
        Attribute::Progress => (FilterGroup::Tracking, format!("Progress ({label})")),
        Attribute::Metadata(_) => (FilterGroup::Metadata, label),
    };
    let operators = COMPARISONS
        .iter()
        .filter(|op| op.supports(value_type))
        .map(|op| op.describe(value_type))
        .collect();
    Some(CatalogFilter {
        name: "attribute",
        group,
        label,
        selector: Some(selector),
        value_type,
        operators,
        options: value_type.options(),
    })
}

pub(super) fn validate(operator: Operator, values: &[ScalarValue]) -> Result<(), Error> {
    let (selector, valid) = match values {
        [ScalarValue::ArrayText(items)] => {
            let [Some(selector), rest @ ..] = items.as_slice() else {
                return Err(Error::Invalid("missing attribute selector".into()));
            };
            let attribute = resolve(selector, operator)?;
            (
                selector,
                !rest.is_empty()
                    && rest
                        .iter()
                        .all(|value| value.as_deref().is_some_and(|text| attribute.accepts(text))),
            )
        }
        [ScalarValue::Text(selector), rest @ ..] => {
            let attribute = resolve(selector, operator)?;
            (
                selector,
                rest.iter().all(
                    |value| matches!(value, ScalarValue::Text(text) if attribute.accepts(text)),
                ),
            )
        }
        _ => return Err(Error::Invalid("missing attribute selector".into())),
    };
    if !valid {
        return Err(Error::Invalid(format!("invalid value for {selector}")));
    }
    Ok(())
}

fn resolve(selector: &str, operator: Operator) -> Result<Attribute, Error> {
    let attribute = Attribute::parse(selector)
        .ok_or_else(|| Error::Invalid("invalid attribute selector".into()))?;
    if !COMPARISONS
        .iter()
        .any(|op| op.name == operator.short_name() && op.supports(attribute.value_type()))
    {
        return Err(Error::Invalid("unsupported attribute comparison".into()));
    }
    Ok(attribute)
}
