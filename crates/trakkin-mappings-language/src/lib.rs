mod ast;
mod author;
mod canonical;
mod evaluate;
mod meaning;
mod parse;
mod resolve;
mod validate;

pub use ast::*;
pub use author::{
    ExpressionForm, FormError, Location, PredicateForm, SelectionForm, Side, StatementForm,
    ValueForm, apply_form, parse_record, replace_statement,
};
pub use evaluate::*;
pub use meaning::*;
pub use parse::{Limits, parse, parse_selection, parse_with_limits};
pub use resolve::{Resolution, ResolutionLimit, resolve};
pub use trakkin_identifiers::{
    Digest, Identifier, MAXIMUM_NATIVE_REF_BYTES, Namespace, NativeRef, ValueError, domain_digest,
};
pub use validate::{
    Comparison, DuplicateAssertion, check_unique_assertions, compare_meanings, contradicts,
};

// The app and the catalog tools both keep evaluated mappings between runs. Bump this when the
// same text starts to mean something different, or they will go on serving the old answer.
pub const EVALUATION_REVISION: i32 = 1;
