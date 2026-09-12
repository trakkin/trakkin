mod client;
mod service;

pub use crate::common::{Failure, FailureKind, Key};
pub use crate::wire::trakkin::library::v1::*;
pub use client::{Client, ClientError};
pub use service::Service;

use crate::codec::Wire;

pub type Result<T> = std::result::Result<T, Failure>;

#[tonic::async_trait]
pub trait LibraryProvider: Send + Sync + 'static {
    async fn list_items(&self, _: Key, _: Option<String>) -> Result<ItemPage> {
        Err(Failure::unsupported())
    }

    // Finds titles that could be added to the library. References the provider doesn't know are ignored.
    async fn lookup(&self, _: Key, _: Vec<String>) -> Result<Vec<Item>> {
        Ok(Vec::new())
    }

    // Changes nothing when the item no longer has the expected revision.
    async fn write(&self, _: Key, _: Write) -> Result<WriteResult> {
        Err(Failure::unsupported())
    }
}

impl WriteResult {
    pub fn applied(item: Item) -> Self {
        Self {
            outcome: Some(write_result::Outcome::Applied(item)),
        }
    }

    pub fn unchanged(item: Item) -> Self {
        Self {
            outcome: Some(write_result::Outcome::Unchanged(item)),
        }
    }

    pub fn conflicted(item: Item) -> Self {
        Self {
            outcome: Some(write_result::Outcome::Conflicted(item)),
        }
    }

    pub fn rejected(failure: Failure) -> Self {
        Self {
            outcome: Some(write_result::Outcome::Rejected(failure.into_wire())),
        }
    }

    // The request was sent, but nothing says whether it arrived.
    pub fn uncertain(failure: Failure) -> Self {
        Self {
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

    // A selection is written as in a mapping, such as `com.thetvdb://series/1 :: episode(season=1, episode=3)`.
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
