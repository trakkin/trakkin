use std::{
    fmt::{self, Write},
    mem,
};

use num_bigint::Sign;
use num_rational::BigRational;

use crate::{
    Annotation, Argument, Composition, Digest, Document, Expression, Record, Relation, Selection,
    Statement, Value, domain_digest,
};

impl Record {
    pub fn assertion_id(&self) -> Digest {
        assertion_id(&self.canonical_statement())
    }

    pub fn canonical_statement(&self) -> String {
        statement(&self.statement, true)
    }

    pub fn authored_statement(&self) -> String {
        authored_statement(&self.statement)
    }

    pub fn format_without_annotation(&self, name: &str) -> String {
        let mut record = self.clone();
        record
            .metadata
            .annotations
            .retain(|annotation| annotation.name.as_str() != name);
        record.format()
    }

    pub fn format(&self) -> String {
        let mut output = String::new();
        for comment in &self.metadata.comments {
            writeln!(output, "#{comment}").unwrap();
        }
        let mut annotations: Vec<_> = self.metadata.annotations.iter().collect();
        annotations.sort_unstable();
        for annotation in annotations {
            writeln!(output, "{annotation}").unwrap();
        }
        writeln!(output, "{}", self.authored_statement()).unwrap();
        output
    }
}

impl Document {
    pub fn format(&self) -> String {
        self.records
            .iter()
            .map(Record::format)
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl fmt::Display for Annotation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "#[{}", self.name)?;
        for argument in &self.arguments {
            match argument {
                Argument::Identifier(identifier) => write!(formatter, " {identifier}")?,
                Argument::Text(text) => write!(formatter, " {}", quote(text))?,
            }
        }
        formatter.write_str("]")
    }
}

/// Identifies a mapping by what it states, whatever its comments and annotations say.
pub(crate) fn assertion_id(canonical_statement: &str) -> Digest {
    domain_digest("trakkin:assertion:v1", canonical_statement.as_bytes())
}

pub(crate) fn authored_statement(value: &Statement) -> String {
    statement(value, false)
}

pub(crate) fn common_weight(left: &Expression, right: &Expression) -> u64 {
    left.selections
        .iter()
        .chain(&right.selections)
        .map(|selection| selection.weight)
        .reduce(gcd)
        .expect("nonempty expressions")
}

fn gcd(mut left: u64, mut right: u64) -> u64 {
    while right != 0 {
        (left, right) = (right, left % right);
    }
    left
}

fn statement(statement: &Statement, canonical: bool) -> String {
    let Statement {
        left,
        operator,
        right,
    } = statement;
    let divisor = if canonical {
        common_weight(left, right)
    } else {
        1
    };
    let mut left = expression(left, divisor, canonical);
    let mut right = expression(right, divisor, canonical);
    if canonical && operator.relation == Relation::Eq && left > right {
        mem::swap(&mut left, &mut right);
    }
    format!("{left} {} {right}", operator.as_str())
}

fn expression(expr: &Expression, divisor: u64, canonical: bool) -> String {
    let mut selections: Vec<_> = expr
        .selections
        .iter()
        .map(|selection| print_selection(selection, divisor, canonical))
        .collect();
    if canonical && expr.composition == Composition::Collective {
        selections.sort_unstable();
    }
    if expr.composition == Composition::Single
        || (canonical && selections.len() == 1 && expr.composition == Composition::Ordered)
    {
        return selections.pop().expect("nonempty expression");
    }
    let joined = selections.join(", ");
    if expr.composition == Composition::Collective {
        format!("{{{joined}}}")
    } else {
        format!("[{joined}]")
    }
}

pub(crate) fn print_selection(selection: &Selection, divisor: u64, canonical: bool) -> String {
    let mut output = reference(selection.root.as_str());
    if let Some(selector) = &selection.selector {
        write!(output, " :: {}(", selector.target).unwrap();
        for (index, (name, predicate)) in selector.predicates.iter().enumerate() {
            if index != 0 {
                output.push_str(", ");
            }
            write!(output, "{name}={}", print_value(&predicate.value)).unwrap();
        }
        output.push(')');
    }
    if let Some((start, end)) = &selection.slice
        && (!canonical || !(start.numer().sign() == Sign::NoSign && end.numer() == end.denom()))
    {
        write!(
            output,
            " @slice({}..{})",
            print_fraction(start),
            print_fraction(end)
        )
        .unwrap();
    }
    let weight = selection.weight / divisor;
    if weight != 1 {
        write!(output, " @{weight}").unwrap();
    }
    output
}

fn print_value(value: &Value) -> String {
    match value {
        Value::Scalar(value) => scalar(value),
        Value::Set(values) => {
            format!(
                "{{{}}}",
                values
                    .iter()
                    .map(|v| scalar(v))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
        Value::Range { lower, upper } => format!(
            "{}..{}",
            scalar(lower),
            upper.as_deref().map_or_else(String::new, scalar)
        ),
    }
}

pub(crate) fn print_fraction(value: &BigRational) -> String {
    format!("{}/{}", value.numer(), value.denom())
}

fn reference(s: &str) -> String {
    if s.chars().all(reference_char) {
        s.into()
    } else {
        quote(s)
    }
}

fn scalar(s: &str) -> String {
    if s.split('.')
        .all(|segment| !segment.is_empty() && segment.bytes().all(scalar_byte))
    {
        s.into()
    } else {
        quote(s)
    }
}

pub(crate) fn quote(s: &str) -> String {
    serde_json::to_string(s).expect("JSON string")
}

pub(crate) fn reference_char(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !",()[]{}<>!#\"@".contains(c)
}

pub(crate) fn scalar_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_:+%/-".contains(&b)
}
