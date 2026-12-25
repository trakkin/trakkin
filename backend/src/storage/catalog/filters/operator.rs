use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::field::FilterType;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[schema(as = FilterOperatorName)]
pub enum Operator {
    #[serde(rename = "eq")]
    Is,
    #[serde(rename = "ne")]
    IsNot,
    #[serde(rename = "ct")]
    Contains,
    #[serde(rename = "ol")]
    Matches,
    #[serde(rename = "il")]
    OneOf,
    #[serde(rename = "ni")]
    NoneOf,
    #[serde(rename = "gt")]
    MoreThan,
    #[serde(rename = "ge")]
    AtLeast,
    #[serde(rename = "lt")]
    LessThan,
    #[serde(rename = "le")]
    AtMost,
    #[serde(rename = "bt")]
    Between,
    #[serde(rename = "nn")]
    Present,
    #[serde(rename = "nl")]
    Missing,
}

#[derive(Clone, Copy, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "How many values the operator takes. A pair supplies both bounds of a range."
)]
pub enum FilterArity {
    None,
    One,
    Pair,
    List,
}

#[derive(Serialize, ToSchema)]
#[schema(description = "An operation supported by a field. Use `name` as the filter's `op`.")]
pub struct FilterOperator {
    pub name: Operator,
    pub label: &'static str,
    pub arity: FilterArity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<&'static str>,
}

impl Operator {
    pub(super) fn supported(value_type: FilterType) -> &'static [Self] {
        use Operator::*;
        match value_type {
            FilterType::Text => &[Is, IsNot, Contains, Matches, OneOf, NoneOf],
            FilterType::Boolean => &[Is, IsNot],
            FilterType::Bytes => &[Is, IsNot, OneOf, NoneOf],
            FilterType::Decimal => &[
                Is, IsNot, MoreThan, AtLeast, LessThan, AtMost, Between, OneOf, NoneOf,
            ],
            FilterType::Integer | FilterType::Date | FilterType::Timestamp => {
                &[Is, IsNot, AtLeast, AtMost, Between, OneOf, NoneOf]
            }
        }
    }

    pub(super) fn opposite(self) -> Option<Self> {
        match self {
            Self::IsNot => Some(Self::Is),
            Self::NoneOf => Some(Self::OneOf),
            Self::Missing => Some(Self::Present),
            _ => None,
        }
    }

    pub(super) fn takes(self, values: usize) -> bool {
        match self.arity() {
            FilterArity::None => values == 0,
            FilterArity::One => values == 1,
            FilterArity::Pair => values == 2,
            FilterArity::List => values > 0,
        }
    }

    pub(super) fn describe(self, value_type: FilterType) -> FilterOperator {
        FilterOperator {
            name: self,
            label: self.label(value_type),
            arity: self.arity(),
            hint: match self {
                Self::Matches => Some(
                    r"Use abc* for a prefix or *abc for a suffix. * matches any text, ? matches one character. Use \* or \? for literal symbols.",
                ),
                Self::OneOf | Self::NoneOf if value_type == FilterType::Text => {
                    Some(r"Separate values with commas. Use \, for a literal comma.")
                }
                _ => None,
            },
        }
    }

    fn label(self, value_type: FilterType) -> &'static str {
        match self {
            Self::Is => "is",
            Self::IsNot => "is not",
            Self::Contains => "contains",
            Self::Matches => "matches",
            Self::OneOf => "is one of",
            Self::NoneOf => "is not one of",
            Self::MoreThan => "greater than",
            Self::AtLeast if value_type == FilterType::Date => "on or after",
            Self::AtLeast => "at least",
            Self::LessThan => "less than",
            Self::AtMost if value_type == FilterType::Date => "on or before",
            Self::AtMost => "at most",
            Self::Between => "between",
            Self::Present => "is present",
            Self::Missing => "is missing",
        }
    }

    fn arity(self) -> FilterArity {
        match self {
            Self::Present | Self::Missing => FilterArity::None,
            Self::Between => FilterArity::Pair,
            Self::OneOf | Self::NoneOf => FilterArity::List,
            _ => FilterArity::One,
        }
    }
}
