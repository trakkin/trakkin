mod client;
mod service;
mod validation;

pub use crate::common::{Context, Failure, FailureKind, Key};
pub use crate::wire::trakkin::library::v1::*;
pub use client::{Client, ClientError};
pub use service::{Service, remaining_budget, require_budget};

use crate::codec::Wire;

pub const MAXIMUM_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAXIMUM_PAGE_SIZE: u32 = 500;

pub type Result<T> = std::result::Result<T, Failure>;

#[tonic::async_trait]
pub trait LibraryProvider: Send + Sync + 'static {
    async fn list_items(&self, _: Key, _: Option<String>, _: u32) -> Result<ItemPage> {
        Err(Failure::unsupported())
    }

    // Finds titles that could be added to the library.
    async fn lookup(&self, _: Key, _: Vec<String>) -> Result<Matches> {
        Err(Failure::unsupported())
    }

    async fn write(&self, _: Key, _: Vec<Write>) -> Result<Writes> {
        Err(Failure::unsupported())
    }
}

impl Match {
    pub fn outcome(reference: String, result: Result<Vec<Item>>) -> Self {
        match result {
            Ok(items) => Self {
                reference,
                items,
                failure: None,
            },
            Err(error) => Self {
                reference,
                items: Vec::new(),
                failure: Some(error.into_wire()),
            },
        }
    }
}

impl WriteResult {
    pub fn applied(item: Item) -> Self {
        Self {
            item: item.key.clone(),
            outcome: Some(write_result::Outcome::Applied(item)),
        }
    }

    pub fn unchanged(item: Item) -> Self {
        Self {
            item: item.key.clone(),
            outcome: Some(write_result::Outcome::Unchanged(item)),
        }
    }

    pub fn conflicted(item: Item) -> Self {
        Self {
            item: item.key.clone(),
            outcome: Some(write_result::Outcome::Conflicted(item)),
        }
    }

    pub fn rejected(item: String, failure: Failure) -> Self {
        Self {
            item,
            outcome: Some(write_result::Outcome::Rejected(failure.into_wire())),
        }
    }

    pub fn uncertain(item: String, failure: Failure) -> Self {
        Self {
            item,
            outcome: Some(write_result::Outcome::Uncertain(failure.into_wire())),
        }
    }
}

impl ContentAddress {
    pub fn reference(reference: impl Into<String>) -> Self {
        Self {
            location: Some(content_address::Location::Reference(reference.into())),
        }
    }

    pub fn selection(selection: impl Into<String>) -> Self {
        Self {
            location: Some(content_address::Location::Selection(selection.into())),
        }
    }

    pub fn counter(reference: impl Into<String>, axis: impl Into<String>) -> Self {
        Self {
            location: Some(content_address::Location::Counter(CounterAddress {
                reference: reference.into(),
                axis: axis.into(),
            })),
        }
    }
}

impl FieldValue {
    pub fn completed(completed: bool) -> Self {
        Self::new(field::Kind::Completed(()), value::Kind::Flag(completed))
    }

    pub fn progress(axis: impl Into<String>, count: u32) -> Self {
        Self::new(
            field::Kind::Progress(axis.into()),
            value::Kind::Count(count),
        )
    }

    fn new(field: field::Kind, value: value::Kind) -> Self {
        Self {
            field: Some(Field { kind: Some(field) }),
            value: Some(Value { kind: Some(value) }),
        }
    }
}
