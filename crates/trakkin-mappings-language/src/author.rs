use std::collections::BTreeMap;

use num_rational::BigRational;
use serde::{Deserialize, Serialize};

use crate::{
    Code, Composition, Diagnostic, Expression, Limits, Operator, Predicate, Record, Selection,
    Selector, Span, Statement, Value, canonical, parse_selection, parse_with_limits,
};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[cfg_attr(
    feature = "schema",
    derive(utoipa::ToSchema),
    schema(description = "A mapping statement in guided form.")
)]
pub struct StatementForm {
    pub operator: Operator,
    pub left: ExpressionForm,
    pub right: ExpressionForm,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[cfg_attr(
    feature = "schema",
    derive(utoipa::ToSchema),
    schema(description = "One side of a mapping statement and how its selections combine.")
)]
pub struct ExpressionForm {
    pub mode: Composition,
    pub selections: Vec<SelectionForm>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[cfg_attr(
    feature = "schema",
    derive(utoipa::ToSchema),
    schema(description = "Content selected from one entry.")
)]
pub struct SelectionForm {
    pub reference: String,
    pub target: String,
    pub predicates: Vec<PredicateForm>,
    pub start: String,
    pub end: String,
    pub weight: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[cfg_attr(
    feature = "schema",
    derive(utoipa::ToSchema),
    schema(description = "A field value that narrows a selection.")
)]
pub struct PredicateForm {
    pub name: String,
    #[serde(flatten)]
    pub value: ValueForm,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[cfg_attr(
    feature = "schema",
    derive(utoipa::ToSchema),
    schema(description = "An exact value, an inclusive range, or a set of values.")
)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ValueForm {
    Exact { value: String },
    Range { lower: String, upper: String },
    Set { values: Vec<String> },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[cfg_attr(
    feature = "schema",
    derive(utoipa::ToSchema),
    schema(description = "A side of a mapping statement.")
)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[cfg_attr(
    feature = "schema",
    derive(utoipa::ToSchema),
    schema(description = "A selection on one side of a statement.")
)]
pub struct Location {
    pub side: Side,
    pub index: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct FormError {
    pub location: Option<Location>,
    pub message: String,
}

pub fn parse_record(source: &str, limits: Limits) -> Result<Record, Diagnostic> {
    parse_with_limits(
        source,
        Limits {
            records: limits.records.min(1),
            ..limits
        },
    )?
    .into_records()
    .pop()
    .ok_or_else(|| Diagnostic::error(Code::Empty, 0..source.len(), "expected one assertion"))
}

pub fn replace_statement(
    source: &str,
    replacement: &Statement,
    limits: Limits,
) -> Result<String, Diagnostic> {
    let statement = replacement.format_with_limits(limits)?;
    if source.trim().is_empty() {
        return Ok(statement);
    }
    match parse_record(source, limits) {
        Ok(existing) => {
            let mut result = source.to_owned();
            result.replace_range(existing.statement_span(), &statement);
            parse_record(&result, limits)?;
            Ok(result)
        }
        Err(error) => {
            let appended = format!("{}\n{statement}", source.trim_end());
            parse_record(&appended, limits).map_err(|_| error)?;
            Ok(appended)
        }
    }
}

pub fn apply_form(source: &str, form: &StatementForm, limits: Limits) -> Result<String, FormError> {
    let statement = form.statement()?;
    replace_statement(source, &statement, limits).map_err(|diagnostic| FormError {
        location: invalid_selection(&statement),
        message: diagnostic.message,
    })
}

fn locations(statement: &Statement) -> impl Iterator<Item = (Location, &Selection)> {
    [
        (Side::Left, &statement.left),
        (Side::Right, &statement.right),
    ]
    .into_iter()
    .flat_map(|(side, expression)| {
        expression
            .selections
            .iter()
            .enumerate()
            .map(move |(index, selection)| (Location { side, index }, selection))
    })
}

fn invalid_selection(statement: &Statement) -> Option<Location> {
    locations(statement)
        .find(|(_, selection)| {
            let unweighted = Selection {
                weight: 1,
                ..(*selection).clone()
            };
            parse_selection(&canonical::print_selection(&unweighted, 1, false)).is_err()
        })
        .map(|(location, _)| location)
}

fn fraction(input: &str) -> Result<BigRational, String> {
    let input = input.trim();
    let (numerator, denominator) = input.split_once('/').unwrap_or((input, "1"));
    let integer = |value: &str| {
        value
            .parse::<u128>()
            .map_err(|_| "Use whole numbers or fractions like 1/2 for slice bounds.".to_owned())
    };
    let denominator = integer(denominator)?;
    if denominator == 0 {
        return Err("Slice denominators must be positive.".to_owned());
    }
    Ok(BigRational::new(
        integer(numerator)?.into(),
        denominator.into(),
    ))
}

impl Statement {
    pub fn format(&self) -> Result<String, Diagnostic> {
        self.format_with_limits(Limits::default())
    }

    pub fn format_with_limits(&self, limits: Limits) -> Result<String, Diagnostic> {
        for expression in [&self.left, &self.right] {
            let count = expression.selections.len();
            if count == 0 || (expression.composition == Composition::Single && count != 1) {
                return Err(Diagnostic::error(
                    Code::Syntax,
                    expression.span.clone(),
                    "expected one selection for a single expression and at least one for a group",
                ));
            }
        }
        if self
            .left
            .selections
            .len()
            .saturating_add(self.right.selections.len())
            > limits.selections_per_record
        {
            return Err(Diagnostic::error(
                Code::Limit,
                0..0,
                "selection limit exceeded",
            ));
        }
        let text = canonical::authored_statement(self);
        Ok(parse_record(&text, limits)?.authored_statement())
    }
}

impl Record {
    pub fn locate(&self, span: &Span) -> Option<Location> {
        locations(&self.statement)
            .find(|(_, selection)| {
                selection.span.start <= span.start && span.end <= selection.span.end
            })
            .map(|(location, _)| location)
    }
}

impl From<&Statement> for StatementForm {
    fn from(statement: &Statement) -> Self {
        Self {
            operator: statement.operator,
            left: ExpressionForm::from(&statement.left),
            right: ExpressionForm::from(&statement.right),
        }
    }
}

impl StatementForm {
    pub fn statement(&self) -> Result<Statement, FormError> {
        Ok(Statement {
            left: self.left.expression(Side::Left)?,
            operator: self.operator,
            right: self.right.expression(Side::Right)?,
        })
    }

    pub fn references(&self) -> impl Iterator<Item = &str> {
        self.left
            .selections
            .iter()
            .chain(&self.right.selections)
            .map(|selection| selection.reference.as_str())
    }
}

impl From<&Expression> for ExpressionForm {
    fn from(expression: &Expression) -> Self {
        Self {
            mode: expression.composition,
            selections: expression
                .selections
                .iter()
                .map(SelectionForm::from)
                .collect(),
        }
    }
}

impl ExpressionForm {
    fn expression(&self, side: Side) -> Result<Expression, FormError> {
        let message = match (self.mode, self.selections.len()) {
            (_, 0) => Some("Each side needs at least one selection."),
            (Composition::Single, 1) | (Composition::Ordered | Composition::Collective, _) => None,
            (Composition::Single, _) => {
                Some("Choose ordered or collective for several selections.")
            }
        };
        if let Some(message) = message {
            return Err(FormError {
                location: None,
                message: message.to_owned(),
            });
        }
        let selections = self
            .selections
            .iter()
            .enumerate()
            .map(|(index, selection)| {
                selection.selection().map_err(|message| FormError {
                    location: Some(Location { side, index }),
                    message,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Expression {
            span: 0..0,
            composition: self.mode,
            selections,
        })
    }
}

impl From<&Selection> for SelectionForm {
    fn from(selection: &Selection) -> Self {
        let (start, end) = selection
            .slice
            .as_ref()
            .map(|(start, end)| (start.to_string(), end.to_string()))
            .unwrap_or_default();
        let (target, predicates) = selection
            .selector
            .as_ref()
            .map(|selector| {
                let predicates = selector
                    .predicates
                    .iter()
                    .map(|(name, predicate)| PredicateForm {
                        name: name.to_string(),
                        value: ValueForm::from(&predicate.value),
                    })
                    .collect();
                (selector.target.to_string(), predicates)
            })
            .unwrap_or_default();
        Self {
            reference: selection.root.to_string(),
            target,
            predicates,
            start,
            end,
            weight: if selection.weight == 1 {
                String::new()
            } else {
                selection.weight.to_string()
            },
        }
    }
}

impl SelectionForm {
    fn selection(&self) -> Result<Selection, String> {
        let root = self
            .reference
            .parse()
            .map_err(|_| "Choose an entry for every selection.".to_owned())?;
        let selector = if self.target.is_empty() {
            None
        } else {
            Some(self.selector()?)
        };
        let slice = if self.start.is_empty() && self.end.is_empty() {
            None
        } else {
            Some((fraction(&self.start)?, fraction(&self.end)?))
        };
        let weight = if self.weight.trim().is_empty() {
            1
        } else {
            self.weight
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|weight| *weight > 0)
                .ok_or_else(|| "Weights must be positive whole numbers.".to_owned())?
        };
        Ok(Selection {
            span: 0..0,
            root,
            selector,
            slice,
            weight,
        })
    }

    fn selector(&self) -> Result<Selector, String> {
        let target = self
            .target
            .parse()
            .map_err(|_| format!("{} is not a valid part name.", self.target))?;
        let mut predicates = BTreeMap::new();
        for predicate in &self.predicates {
            let name = predicate
                .name
                .parse()
                .map_err(|_| format!("{} is not a valid field name.", predicate.name))?;
            let predicate = Predicate {
                span: 0..0,
                value: Value::from(&predicate.value),
            };
            if predicates.insert(name, predicate).is_some() {
                return Err("Use each field only once.".to_owned());
            }
        }
        Ok(Selector { target, predicates })
    }
}

impl From<&Value> for ValueForm {
    fn from(value: &Value) -> Self {
        match value {
            Value::Scalar(value) => Self::Exact {
                value: value.clone(),
            },
            Value::Range { lower, upper } => Self::Range {
                lower: lower.clone(),
                upper: upper.clone().unwrap_or_default(),
            },
            Value::Set(values) => Self::Set {
                values: values.clone(),
            },
        }
    }
}

impl From<&ValueForm> for Value {
    fn from(value: &ValueForm) -> Self {
        match value {
            ValueForm::Exact { value } => Self::Scalar(value.clone()),
            ValueForm::Range { lower, upper } => Self::Range {
                lower: lower.clone(),
                upper: (!upper.is_empty()).then(|| upper.clone()),
            },
            ValueForm::Set { values } => Self::Set(values.clone()),
        }
    }
}
