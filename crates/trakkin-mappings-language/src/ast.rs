use std::{collections::BTreeMap, ops::Range};

use num_rational::BigRational;
use serde::{Deserialize, Serialize};

use crate::{Digest, Identifier, NativeRef};

pub type Span = Range<usize>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Code {
    Syntax,
    Limit,
    Duplicate,
    Metadata,
    Namespace,
    Predicate,
    Empty,
    Slice,
    Overlap,
    Extent,
    Weight,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[cfg_attr(
    feature = "schema",
    derive(utoipa::ToSchema),
    schema(description = "Whether a diagnostic blocks the mapping.")
)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
#[error("{code:?} at bytes {span:?}: {message}")]
pub struct Diagnostic {
    pub code: Code,
    pub severity: Severity,
    pub span: Span,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Document {
    pub(crate) records: Vec<Record>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    pub(crate) span: Span,
    pub(crate) statement_span: Span,
    pub(crate) revision: Digest,
    pub(crate) statement: Statement,
    pub(crate) metadata: Metadata,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Metadata {
    pub comments: Vec<String>,
    pub annotations: Vec<Annotation>,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Annotation {
    pub name: Identifier,
    pub arguments: Vec<Argument>,
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum Argument {
    Identifier(Identifier),
    Text(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Statement {
    pub left: Expression,
    pub operator: Operator,
    pub right: Expression,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Operator {
    pub relation: Relation,
    pub polarity: Polarity,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Relation {
    Eq,
    Implies,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Polarity {
    Assert,
    Reject,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[cfg_attr(
    feature = "schema",
    derive(utoipa::ToSchema),
    schema(description = "How the selections on one side combine.")
)]
#[serde(rename_all = "lowercase")]
pub enum Composition {
    Single,
    Ordered,
    Collective,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Expression {
    pub span: Span,
    pub composition: Composition,
    pub selections: Vec<Selection>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Selection {
    pub span: Span,
    pub root: NativeRef,
    pub selector: Option<Selector>,
    pub slice: Option<(BigRational, BigRational)>,
    pub weight: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Selector {
    pub target: Identifier,
    pub predicates: BTreeMap<Identifier, Predicate>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Predicate {
    pub span: Span,
    pub value: Value,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Value {
    Scalar(String),
    Set(Vec<String>),
    Range {
        lower: String,
        upper: Option<String>,
    },
}

impl Diagnostic {
    pub(crate) fn error(code: Code, span: Span, message: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Error,
            span,
            message: message.into(),
        }
    }
}

impl Document {
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    pub fn into_records(self) -> Vec<Record> {
        self.records
    }
}

impl Record {
    pub fn span(&self) -> Span {
        self.span.clone()
    }

    pub fn statement_span(&self) -> Span {
        self.statement_span.clone()
    }

    pub fn revision(&self) -> &Digest {
        &self.revision
    }

    pub fn statement(&self) -> &Statement {
        &self.statement
    }

    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }
}

impl Metadata {
    pub fn annotation(&self, name: &str) -> Option<&Annotation> {
        self.annotations
            .iter()
            .find(|annotation| annotation.name.as_str() == name)
    }
}

impl Statement {
    pub fn selections(&self) -> impl Iterator<Item = &Selection> {
        self.left.selections.iter().chain(&self.right.selections)
    }
}

impl Relation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Eq => "eq",
            Self::Implies => "implies",
        }
    }
}

impl Operator {
    pub const ALL: [Self; 4] = [
        Self {
            relation: Relation::Eq,
            polarity: Polarity::Assert,
        },
        Self {
            relation: Relation::Implies,
            polarity: Polarity::Assert,
        },
        Self {
            relation: Relation::Eq,
            polarity: Polarity::Reject,
        },
        Self {
            relation: Relation::Implies,
            polarity: Polarity::Reject,
        },
    ];

    pub fn as_str(self) -> &'static str {
        match (self.relation, self.polarity) {
            (Relation::Eq, Polarity::Assert) => "<=>",
            (Relation::Eq, Polarity::Reject) => "!<=>",
            (Relation::Implies, Polarity::Assert) => "=>",
            (Relation::Implies, Polarity::Reject) => "!=>",
        }
    }
}

impl TryFrom<String> for Operator {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::ALL
            .into_iter()
            .find(|operator| operator.as_str() == value)
            .ok_or_else(|| format!("unknown relation operator {value}"))
    }
}

impl From<Operator> for String {
    fn from(operator: Operator) -> Self {
        operator.as_str().to_owned()
    }
}

#[cfg(feature = "schema")]
impl utoipa::PartialSchema for Operator {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        utoipa::openapi::schema::ObjectBuilder::new()
            .schema_type(utoipa::openapi::schema::Type::String)
            .description(Some("How the left side relates to the right side."))
            .enum_values(Some(Self::ALL.map(Self::as_str)))
            .into()
    }
}

#[cfg(feature = "schema")]
impl utoipa::ToSchema for Operator {}
