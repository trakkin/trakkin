use std::{
    collections::{BTreeMap, BTreeSet},
    mem,
    str::FromStr,
};

use num_bigint::{BigInt, Sign};
use num_rational::BigRational;

use crate::{
    Annotation, Argument, Code, Composition, Diagnostic, Digest, Document, Expression, Identifier,
    Metadata, NativeRef, Operator, Polarity, Predicate, Record, Relation, Selection, Selector,
    Statement, Value,
    canonical::{reference_char, scalar_byte},
};

/// The digits of the largest 128-bit number.
const MAX_FRACTION_DIGITS: usize = 39;
const MAX_PREDICATES: usize = 16;
const MAX_SELECTION_BYTES: usize = 4096;
const MAX_SET_MEMBERS: usize = 256;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub bytes: usize,
    pub records: usize,
    pub selections_per_record: usize,
}

struct Cursor<'a> {
    source: &'a str,
    remaining: &'a str,
    base: usize,
    selections: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            bytes: 64 * 1024,
            records: 100,
            selections_per_record: 256,
        }
    }
}

impl<'a> Cursor<'a> {
    fn offset(&self) -> usize {
        self.base + self.source.len() - self.remaining.len()
    }

    fn error(&self, code: Code, message: impl Into<String>) -> Diagnostic {
        let start = self.offset();
        let end = start + self.remaining.chars().next().map_or(0, char::len_utf8);
        Diagnostic::error(code, start..end, message)
    }

    fn line(&self) -> &'a str {
        let line = self.remaining.split('\n').next().unwrap_or_default();
        line.strip_suffix('\r').unwrap_or(line)
    }

    fn next_line(&mut self) {
        self.remaining = self.remaining.split_once('\n').map_or("", |(_, rest)| rest);
    }

    fn take_while(&mut self, test: impl Fn(char) -> bool) -> &'a str {
        let tail = self.remaining.trim_start_matches(test);
        let token = &self.remaining[..self.remaining.len() - tail.len()];
        self.remaining = tail;
        token
    }

    fn space(&mut self) -> bool {
        !self.take_while(char::is_whitespace).is_empty()
    }

    fn horizontal_space(&mut self) {
        self.take_while(|c| c.is_whitespace() && c != '\n');
    }

    fn require_space(&mut self) -> Result<(), Diagnostic> {
        if self.space() {
            Ok(())
        } else {
            Err(self.error(Code::Syntax, "Expected a space."))
        }
    }

    fn eat(&mut self, token: &str) -> bool {
        if let Some(tail) = self.remaining.strip_prefix(token) {
            self.remaining = tail;
            true
        } else {
            false
        }
    }

    fn require(&mut self, token: &str) -> Result<(), Diagnostic> {
        if self.eat(token) {
            Ok(())
        } else {
            Err(self.error(Code::Syntax, format!("Expected {token:?}.")))
        }
    }

    fn separator(&mut self, token: &str) -> Result<(), Diagnostic> {
        self.space();
        self.require(token)?;
        self.space();
        Ok(())
    }

    fn postfix(&mut self, token: &str) -> bool {
        let before = self.remaining;
        if self.space() && self.eat(token) {
            return true;
        }
        self.remaining = before;
        false
    }

    fn typed<T: FromStr>(&self, token: &str, start: usize, kind: &str) -> Result<T, Diagnostic> {
        token.parse().map_err(|_| {
            Diagnostic::error(
                Code::Syntax,
                start..self.offset(),
                format!("This isn't a valid {kind}."),
            )
        })
    }

    fn identifier(&mut self) -> Result<Identifier, Diagnostic> {
        let start = self.offset();
        let token = self.take_while(|c| c.is_ascii_alphanumeric() || "_-".contains(c));
        self.typed(token, start, "name for a part or field")
    }

    fn quoted(&mut self) -> Result<String, Diagnostic> {
        let start = self.offset();
        let original = self.remaining;
        self.require("\"")?;
        let mut escaped = false;
        for (index, character) in self.remaining.char_indices() {
            if character == '\n' || character == '\r' {
                break;
            }
            if character == '"' && !escaped {
                let length = index + 2;
                self.remaining = &original[length..];
                return serde_json::from_str(&original[..length]).map_err(|error| {
                    Diagnostic::error(
                        Code::Syntax,
                        start..self.offset(),
                        format!("This quoted text is invalid: {error}."),
                    )
                });
            }
            escaped = character == '\\' && !escaped;
        }
        Err(Diagnostic::error(
            Code::Syntax,
            start..start + self.line().len() + 1,
            "The closing quote is missing.",
        ))
    }

    fn reference(&mut self) -> Result<NativeRef, Diagnostic> {
        let start = self.offset();
        if self.remaining.starts_with('"') {
            let token = self.quoted()?;
            self.typed(&token, start, "native reference")
        } else {
            let token = self.take_while(reference_char);
            self.typed(token, start, "native reference")
        }
    }

    fn scalar(&mut self) -> Result<String, Diagnostic> {
        if self.remaining.starts_with('"') {
            return self.quoted();
        }
        let start = self.remaining;
        if self
            .take_while(|c| c.is_ascii() && scalar_byte(c as u8))
            .is_empty()
        {
            return Err(self.error(Code::Syntax, "Expected a value."));
        }
        while self.remaining.starts_with('.') && !self.remaining.starts_with("..") {
            self.eat(".");
            if self
                .take_while(|c| c.is_ascii() && scalar_byte(c as u8))
                .is_empty()
            {
                return Err(self.error(Code::Syntax, "Expected a value after the dot."));
            }
        }
        Ok(start[..start.len() - self.remaining.len()].into())
    }

    fn digits(&mut self) -> Result<&'a str, Diagnostic> {
        let start = self.offset();
        let digits = self.take_while(|c| c.is_ascii_digit());
        if !canonical_unsigned(digits) {
            return Err(Diagnostic::error(
                Code::Syntax,
                start..self.offset(),
                "Expected a whole number without leading zeros.",
            ));
        }
        Ok(digits)
    }

    fn fraction(&mut self) -> Result<BigRational, Diagnostic> {
        let start = self.offset();
        let numerator = self.digits()?;
        let denominator = if self.eat("/") { self.digits()? } else { "1" };
        if numerator.len() > MAX_FRACTION_DIGITS || denominator.len() > MAX_FRACTION_DIGITS {
            return Err(Diagnostic::error(
                Code::Limit,
                start..self.offset(),
                "This fraction is too large.",
            ));
        }
        let numerator: u128 = self.typed(numerator, start, "fraction numerator")?;
        let denominator: u128 = self.typed(denominator, start, "fraction denominator")?;
        if denominator == 0 {
            return Err(Diagnostic::error(
                Code::Slice,
                start..self.offset(),
                "The denominator of a fraction must be positive.",
            ));
        }
        Ok(BigRational::new(numerator.into(), denominator.into()))
    }

    fn value(&mut self) -> Result<Value, Diagnostic> {
        if self.eat("{") {
            let mut values = BTreeSet::new();
            loop {
                self.space();
                let start = self.offset();
                let value = self.scalar()?;
                if !values.insert(value) {
                    return Err(Diagnostic::error(
                        Code::Duplicate,
                        start..self.offset(),
                        "This value is already in the set.",
                    ));
                }
                if values.len() > MAX_SET_MEMBERS {
                    return Err(self.error(Code::Limit, "This set has too many values."));
                }
                self.space();
                if self.eat("}") {
                    break;
                }
                self.require(",")?;
            }
            return Ok(if values.len() == 1 {
                Value::Scalar(values.pop_first().expect("singleton set"))
            } else {
                Value::Set(values.into_iter().collect())
            });
        }
        if self.remaining.starts_with("..") {
            return Err(self.error(Code::Predicate, "A range needs a lower bound."));
        }
        let scalar = self.scalar()?;
        self.space();
        if !self.eat("..") {
            return Ok(Value::Scalar(scalar));
        }
        self.space();
        let upper = if self.remaining.starts_with([',', ')']) {
            None
        } else {
            Some(self.scalar()?)
        };
        if !canonical_integer(&scalar)
            || upper.as_deref().is_some_and(|end| !canonical_integer(end))
        {
            return Err(self.error(
                Code::Predicate,
                "The bounds of a range must be whole numbers without leading zeros.",
            ));
        }
        Ok(Value::Range {
            lower: scalar,
            upper,
        })
    }

    fn selector(&mut self) -> Result<Selector, Diagnostic> {
        self.space();
        let target = self.identifier()?;
        self.separator("(")?;
        let mut predicates = BTreeMap::new();
        let mut seen_range = false;
        if !self.eat(")") {
            loop {
                let start = self.offset();
                let name = self.identifier()?;
                self.separator("=")?;
                let value = self.value()?;
                if matches!(value, Value::Range { .. }) && mem::replace(&mut seen_range, true) {
                    return Err(self.error(Code::Predicate, "Only one field can have a range."));
                }
                let span = start..self.offset();
                if predicates
                    .insert(
                        name,
                        Predicate {
                            span: span.clone(),
                            value,
                        },
                    )
                    .is_some()
                {
                    return Err(Diagnostic::error(
                        Code::Duplicate,
                        span,
                        "Use each field only once.",
                    ));
                }
                if predicates.len() > MAX_PREDICATES {
                    return Err(self.error(Code::Limit, "This selector has too many fields."));
                }
                self.space();
                if self.eat(")") {
                    break;
                }
                self.separator(",")?;
            }
        }
        Ok(Selector { target, predicates })
    }

    fn selection(&mut self) -> Result<Selection, Diagnostic> {
        if self.selections == 0 {
            return Err(self.error(Code::Limit, "There are too many selections."));
        }
        self.selections -= 1;
        let start = self.offset();
        let root = self.reference()?;
        let selector = self.postfix("::").then(|| self.selector()).transpose()?;
        let slice = if self.postfix("@slice") {
            self.separator("(")?;
            let lower = self.fraction()?;
            self.separator("..")?;
            let upper = self.fraction()?;
            self.space();
            self.require(")")?;
            if lower.numer().sign() == Sign::Minus
                || lower >= upper
                || upper > BigRational::from_integer(BigInt::from(1))
            {
                return Err(Diagnostic::error(
                    Code::Slice,
                    start..self.offset(),
                    "A slice must start before it ends, both between 0 and 1.",
                ));
            }
            Some((lower, upper))
        } else {
            None
        };
        let weight = if self.postfix("@") {
            let start = self.offset();
            let digits = self.digits()?;
            let weight: u64 = self.typed(digits, start, "64-bit weight")?;
            if weight == 0 {
                return Err(Diagnostic::error(
                    Code::Weight,
                    start..self.offset(),
                    "The weight must be positive.",
                ));
            }
            weight
        } else {
            1
        };
        Ok(Selection {
            span: start..self.offset(),
            root,
            selector,
            slice,
            weight,
        })
    }

    fn expression(&mut self) -> Result<Expression, Diagnostic> {
        let start = self.offset();
        let (composition, end) = if self.eat("[") {
            (Composition::Ordered, "]")
        } else if self.eat("{") {
            (Composition::Collective, "}")
        } else {
            let selection = self.selection()?;
            return Ok(Expression {
                span: start..self.offset(),
                composition: Composition::Single,
                selections: vec![selection],
            });
        };
        let mut selections = Vec::new();
        loop {
            self.space();
            selections.push(self.selection()?);
            self.space();
            if self.eat(end) {
                break;
            }
            self.require(",")?;
        }
        Ok(Expression {
            span: start..self.offset(),
            composition,
            selections,
        })
    }

    fn statement(&mut self) -> Result<Statement, Diagnostic> {
        let left = self.expression()?;
        self.require_space()?;
        let polarity = if self.eat("!") {
            Polarity::Reject
        } else {
            Polarity::Assert
        };
        let relation = if self.eat("<=>") {
            Relation::Eq
        } else if self.eat("=>") {
            Relation::Implies
        } else {
            return Err(self.error(Code::Syntax, "Expected <=>, =>, !<=> or !=>."));
        };
        self.require_space()?;
        let right = self.expression()?;
        Ok(Statement {
            left,
            operator: Operator { relation, polarity },
            right,
        })
    }

    fn annotation(&mut self) -> Result<Annotation, Diagnostic> {
        let start = self.offset();
        self.require("#[")?;
        self.horizontal_space();
        let name = self.identifier()?;
        let mut arguments = Vec::new();
        loop {
            let spaced = !self.take_while(|c| c == ' ' || c == '\t').is_empty();
            if self.eat("]") {
                break;
            }
            if !spaced {
                return Err(self.error(Code::Syntax, "Expected a space or \"]\"."));
            }
            arguments.push(if self.remaining.starts_with('"') {
                Argument::Text(self.quoted()?)
            } else {
                Argument::Identifier(self.identifier()?)
            });
        }
        self.horizontal_space();
        if !self.remaining.trim_end_matches('\r').is_empty() {
            return Err(self.error(Code::Syntax, "Unexpected text after the annotation."));
        }
        if arguments
            .iter()
            .any(|argument| matches!(argument, Argument::Text(text) if text.chars().any(char::is_control)))
        {
            return Err(Diagnostic::error(
                Code::Metadata,
                start..self.offset(),
                "Annotation text can't contain control characters.",
            ));
        }
        Ok(Annotation { name, arguments })
    }
}

pub fn parse(source: &str) -> Result<Document, Diagnostic> {
    parse_with_limits(source, Limits::default())
}

pub fn parse_selection(source: &str) -> Result<Selection, Diagnostic> {
    if source.len() > MAX_SELECTION_BYTES {
        return Err(Diagnostic::error(
            Code::Limit,
            0..source.len(),
            "This selection is too long.",
        ));
    }
    let mut cursor = Cursor {
        source,
        remaining: source,
        base: 0,
        selections: 1,
    };
    cursor.space();
    let selection = cursor.selection()?;
    cursor.space();
    if !cursor.remaining.is_empty() || selection.weight != 1 {
        return Err(cursor.error(Code::Syntax, "Expected one selection without a weight."));
    }
    Ok(selection)
}

pub fn parse_with_limits(source: &str, limits: Limits) -> Result<Document, Diagnostic> {
    if source.len() > limits.bytes {
        return Err(Diagnostic::error(
            Code::Limit,
            0..source.len(),
            "This text is too long.",
        ));
    }
    let mut cursor = Cursor {
        source,
        remaining: source,
        base: 0,
        selections: limits.selections_per_record,
    };
    let mut records = Vec::new();
    let mut block_end = 0;
    while !cursor.remaining.is_empty() {
        if cursor.line().trim().is_empty() {
            cursor.next_line();
            continue;
        }
        if records.len() >= limits.records {
            return Err(cursor.error(Code::Limit, "There are too many mappings."));
        }
        let start = cursor.offset();
        let metadata = headers(&mut cursor)?;
        cursor.space();
        let statement_start = cursor.offset();
        if block_end <= statement_start {
            block_end = statement_start;
            for physical in cursor.remaining.split_inclusive('\n') {
                if physical.trim().is_empty() || physical.trim_start().starts_with('#') {
                    break;
                }
                block_end += physical.len();
            }
        }
        let mut block = Cursor {
            source: &source[statement_start..block_end],
            remaining: &source[statement_start..block_end],
            base: statement_start,
            selections: limits.selections_per_record,
        };
        let statement = block.statement()?;
        let statement_end = block.offset();
        if !block.line().trim().is_empty() {
            block.horizontal_space();
            return Err(block.error(Code::Syntax, "Unexpected text after the statement."));
        }
        cursor.remaining = &source[statement_end..];
        cursor.next_line();
        if source[statement_start..statement_end].contains('\n') && !cursor.line().trim().is_empty()
        {
            return Err(cursor.error(
                Code::Syntax,
                "Add a blank line after a mapping that spans several lines.",
            ));
        }
        let span = start..cursor.offset();
        records.push(Record {
            revision: Digest::of_bytes(source.as_bytes().get(span.clone()).expect("record span")),
            span,
            statement_span: statement_start..statement_end,
            statement,
            metadata,
        });
    }
    Ok(Document { records })
}

fn headers(cursor: &mut Cursor<'_>) -> Result<Metadata, Diagnostic> {
    let mut metadata = Metadata::default();
    loop {
        let physical = cursor.line();
        let line = physical.trim_start();
        let start = cursor.offset() + physical.len() - line.len();
        if line.starts_with("#[") {
            let mut header = Cursor {
                source: line,
                remaining: line,
                base: start,
                selections: 0,
            };
            metadata.annotations.push(header.annotation()?);
        } else if let Some(comment) = line.strip_prefix('#') {
            metadata.comments.push(comment.into());
        } else {
            break;
        }
        cursor.next_line();
        if cursor.line().trim().is_empty() {
            return Err(cursor.error(
                Code::Syntax,
                "Annotations and comments need a statement directly below them.",
            ));
        }
    }
    Ok(metadata)
}

fn canonical_integer(value: &str) -> bool {
    value != "-0" && canonical_unsigned(value.strip_prefix('-').unwrap_or(value))
}

fn canonical_unsigned(value: &str) -> bool {
    !value.is_empty()
        && (value == "0" || !value.starts_with('0'))
        && value.bytes().all(|b| b.is_ascii_digit())
}
