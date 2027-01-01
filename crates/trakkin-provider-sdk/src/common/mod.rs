mod budget;
mod context;
mod date;
mod error;
mod identity;
mod scalar;
pub(crate) mod time;
mod validation;

pub(crate) use budget::DEADLINE;
pub use budget::{remaining_budget, require_budget};
pub use context::Context;
pub use date::CalendarDate;
pub use error::{Failure, FailureKind, FailureRetryAdvice, FieldProblem, Result};
pub use identity::Key;
pub use scalar::ScalarValue;
pub(crate) use scalar::hex_bytes;
pub use time::now_milliseconds;
pub use validation::ValidationError;
pub(crate) use validation::{MAX_KEY_BYTES, checked, key, require, text, unique};

pub const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
