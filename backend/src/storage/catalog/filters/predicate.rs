use sqlx::{Postgres, QueryBuilder};

use super::{
    Operator,
    field::{FilterType, Target},
};
use crate::storage::{contains_pattern, escape_like};

pub(super) struct Predicate {
    pub target: Target,
    pub value_type: FilterType,
    pub operator: Operator,
    pub values: Vec<String>,
}

#[derive(Clone, Copy)]
struct Operand {
    column: &'static str,
    before: &'static str,
    after: &'static str,
}

impl Operand {
    fn new(column: &'static str, value_type: FilterType) -> Self {
        Self {
            column,
            before: "",
            after: match value_type {
                FilterType::Integer | FilterType::Decimal | FilterType::Timestamp => "::numeric",
                FilterType::Boolean => "::boolean",
                FilterType::Text | FilterType::Date | FilterType::Bytes => "",
            },
        }
    }

    fn folded(column: &'static str) -> Self {
        Self {
            column,
            before: "lower(",
            after: ")",
        }
    }
}

impl Predicate {
    /// Excluding a value still selects only from the items that have one.
    pub fn push(&self, sql: &mut QueryBuilder<Postgres>) {
        match self.operator.opposite() {
            Some(Operator::Present) => {
                sql.push("NOT (");
                self.push_condition(sql, Operator::Present);
                sql.push(")");
            }
            Some(opposite) => {
                sql.push("(");
                self.push_condition(sql, Operator::Present);
                sql.push(" AND NOT (");
                self.push_condition(sql, opposite);
                sql.push("))");
            }
            None => self.push_condition(sql, self.operator),
        }
    }

    fn push_condition(&self, sql: &mut QueryBuilder<Postgres>, operator: Operator) {
        match &self.target {
            Target::Title => {
                self.push_comparison(sql, operator, Operand::folded("lower(media.title)"));
            }
            Target::Column(column) => {
                self.push_comparison(sql, operator, Operand::new(column, self.value_type));
            }
            Target::References => {
                sql.push("EXISTS (SELECT 1 FROM unnest(media.item_references) reference WHERE ");
                self.push_comparison(sql, operator, Operand::new("reference", self.value_type));
                sql.push(")");
            }
            Target::Attribute(selector) => {
                sql.push(
                    "EXISTS (SELECT 1 FROM unnest(media.attributes) field WHERE field.selector = ",
                )
                .push_bind(selector.clone());
                if operator != Operator::Present {
                    let operand = match self.value_type {
                        FilterType::Integer | FilterType::Decimal | FilterType::Timestamp => {
                            Operand::new("field.amount", self.value_type)
                        }
                        _ => Operand::folded("lower(field.content)"),
                    };
                    sql.push(" AND ");
                    self.push_comparison(sql, operator, operand);
                }
                sql.push(")");
            }
        }
    }

    fn push_comparison(
        &self,
        sql: &mut QueryBuilder<Postgres>,
        operator: Operator,
        operand: Operand,
    ) {
        let (symbol, close) = match operator {
            Operator::Is => (" = ", ""),
            Operator::Contains | Operator::Matches => (" LIKE ", ""),
            Operator::MoreThan => (" > ", ""),
            Operator::AtLeast => (" >= ", ""),
            Operator::LessThan => (" < ", ""),
            Operator::AtMost => (" <= ", ""),
            Operator::Between => (" BETWEEN ", ""),
            Operator::OneOf => (" IN (", ")"),
            Operator::Present => (" IS NOT NULL", ""),
            Operator::IsNot | Operator::NoneOf | Operator::Missing => {
                unreachable!("a condition compares with the opposite of a negative operator")
            }
        };
        sql.push(operand.column).push(symbol);
        if operator == Operator::Present {
            return;
        }
        for (index, value) in self.values.iter().enumerate() {
            if index > 0 {
                sql.push(if operator == Operator::Between {
                    " AND "
                } else {
                    ", "
                });
            }
            let value = match operator {
                Operator::Contains => contains_pattern(value),
                Operator::Matches => wildcard_pattern(value),
                _ => value.clone(),
            };
            sql.push(operand.before)
                .push_bind(value)
                .push(operand.after);
        }
        sql.push(close);
    }
}

fn wildcard_pattern(input: &str) -> String {
    let mut pattern = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '*' => pattern.push('%'),
            '?' => pattern.push('_'),
            '\\' => {
                let escaped = chars.next_if(|next| matches!(next, '*' | '?' | '\\'));
                pattern.push_str(&escape_like(&escaped.unwrap_or(ch).to_string()));
            }
            _ => pattern.push_str(&escape_like(&ch.to_string())),
        }
    }
    pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_is_literal_and_only_matches_interprets_wildcards() {
        assert_eq!(wildcard_pattern(r"id_*\?100%?\*"), r"id\_%?100\%_*");
        assert_eq!(wildcard_pattern("a\\b\\"), r"a\\b\\");
        assert_eq!(wildcard_pattern(r"a\\*?"), r"a\\%_");
        assert_eq!(wildcard_pattern("?\u{2600}*"), "_\u{2600}%");
        assert_eq!(contains_pattern(r"id_*\?100%"), r"%id\_*\\?100\%%");
    }
}
