use sift_query::{CustomOperator, Operator, QueryPolicy, ValueType};

use super::{FilterOperator, FilterType};

const COMPARISONS: &[(&str, Operator, &str)] = &[
    ("refIs", Operator::Eq, "{field} @> ARRAY[{0}]"),
    ("refIsNot", Operator::Ne, "NOT ({field} @> ARRAY[{0}])"),
    (
        "refContains",
        Operator::Contain,
        "EXISTS (SELECT 1 FROM unnest({field}) ref WHERE strpos(ref, {0}) > 0)",
    ),
    (
        "refMatches",
        Operator::OrLike,
        "EXISTS (SELECT 1 FROM unnest({field}) ref WHERE ref LIKE {0})",
    ),
    ("refIn", Operator::InList, "{field} && {0}"),
    ("refNotIn", Operator::NotIn, "NOT ({field} && {0})"),
];

pub(super) fn operator(name: &str) -> Option<Operator> {
    COMPARISONS
        .iter()
        .find(|(id, _, _)| *id == name)
        .map(|&(_, op, _)| op)
}

pub(super) fn register(mut policy: QueryPolicy) -> QueryPolicy {
    for &(name, operator, sql) in COMPARISONS {
        let input = match operator {
            Operator::InList | Operator::NotIn => ValueType::ArrayText,
            _ => ValueType::Text,
        };
        let query = CustomOperator::typed(name, sql, 1, ValueType::ArrayText, input)
            .expect("valid reference comparison");
        policy = policy
            .with_custom_operator(query, input)
            .expect("unique reference operator");
    }
    policy
}

pub(super) fn operators() -> impl Iterator<Item = FilterOperator> {
    COMPARISONS
        .iter()
        .map(|&(name, operator, _)| FilterOperator {
            name,
            ..FilterOperator::builtin(operator, FilterType::Text)
        })
}
