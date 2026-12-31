mod additions;
mod client;
mod rating;
mod service;
mod validation;

pub use crate::common::{Context, Failure, FailureKind, Key};
pub use crate::wire::trakkin::library::v1::*;
pub use client::{Client, ClientError};
pub use rating::canonical_rating;
pub use service::{Service, remaining_budget, require_budget};

use crate::codec::Wire;

pub const MAXIMUM_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAXIMUM_PAGE_SIZE: u32 = 500;

pub type Result<T> = std::result::Result<T, Failure>;
pub type SignalStream = std::pin::Pin<Box<dyn tokio_stream::Stream<Item = Result<Signal>> + Send>>;

#[tonic::async_trait]
pub trait LibraryProvider: Send + Sync + 'static {
    async fn describe(&self, _: Key) -> Result<Profile> {
        Err(Failure::unsupported())
    }

    async fn list_items(&self, _: Key, _: Option<String>, _: u32) -> Result<ItemPage> {
        Err(Failure::unsupported())
    }

    async fn get_items(&self, _: Key, _: Vec<String>) -> Result<Items> {
        Err(Failure::unsupported())
    }

    async fn lookup(&self, _: Key, _: Vec<String>) -> Result<Matches> {
        Err(Failure::unsupported())
    }

    async fn get_event(&self, _: Key, _: String, _: String) -> Result<Event> {
        Err(Failure::unsupported())
    }

    async fn list_events(
        &self,
        _: Key,
        _: Option<String>,
        _: u32,
        _: Option<crate::Timestamp>,
        _: Option<String>,
    ) -> Result<EventPage> {
        Err(Failure::unsupported())
    }

    async fn follow(&self, _: Key, _: Option<String>) -> Result<SignalStream> {
        Err(Failure::unsupported())
    }

    async fn callback(&self, _: CallbackRequest) -> Result<CallbackResponse> {
        Err(Failure::unsupported())
    }

    async fn write(&self, _: Key, _: Vec<Write>) -> Result<Writes> {
        Err(Failure::unsupported())
    }
}

impl ItemResult {
    pub fn outcome(key: String, result: Result<Option<Item>>) -> Self {
        use item_result::Outcome;
        let outcome = match result {
            Ok(Some(item)) => Outcome::Found(item),
            Ok(None) => Outcome::Absent(()),
            Err(error) => Outcome::Unavailable(error.into_wire()),
        };
        Self {
            key,
            outcome: Some(outcome),
        }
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
            native_event_id: None,
            outcome: Some(write_result::Outcome::Applied(item)),
        }
    }

    pub fn unchanged(item: Item) -> Self {
        Self {
            item: item.key.clone(),
            native_event_id: None,
            outcome: Some(write_result::Outcome::Unchanged(item)),
        }
    }

    pub fn conflicted(item: Item) -> Self {
        Self {
            item: item.key.clone(),
            native_event_id: None,
            outcome: Some(write_result::Outcome::Conflicted(item)),
        }
    }

    pub fn rejected(item: String, failure: Failure) -> Self {
        Self {
            item,
            native_event_id: None,
            outcome: Some(write_result::Outcome::Rejected(failure.into_wire())),
        }
    }

    pub fn uncertain(item: String, failure: Failure) -> Self {
        Self {
            item,
            native_event_id: None,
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

    pub fn counter(
        reference: impl Into<String>,
        axis: impl Into<String>,
        field: impl Into<String>,
    ) -> Self {
        Self::scaled_counter(reference, axis, field, std::num::NonZeroU32::MIN)
    }

    pub fn scaled_counter(
        reference: impl Into<String>,
        axis: impl Into<String>,
        field: impl Into<String>,
        ticks_per_unit: std::num::NonZeroU32,
    ) -> Self {
        Self {
            location: Some(content_address::Location::Counter(CounterAddress {
                reference: reference.into(),
                axis: axis.into(),
                field: field.into(),
                ticks_per_unit: ticks_per_unit.get(),
            })),
        }
    }
}

impl Field {
    pub fn new(kind: field::Kind) -> Self {
        Self { kind: Some(kind) }
    }
}

impl FieldProfile {
    pub fn membership(key: impl Into<String>, list: ListProfile, writable: bool) -> Self {
        Self {
            field: Some(Field::new(field::Kind::Membership(key.into()))),
            list: Some(list),
            writable,
            ..Default::default()
        }
    }
}

impl Observation {
    pub fn membership(key: impl Into<String>, member: bool) -> Self {
        Self::new(
            field::Kind::Membership(key.into()),
            value::Kind::Flag(member),
        )
    }

    pub fn new(field: field::Kind, value: value::Kind) -> Self {
        Self {
            field: Some(Field::new(field)),
            value: Some(Value { kind: Some(value) }),
            ..Default::default()
        }
    }

    /// Reports whether an item was finished, dated by its last play if that was the only one.
    /// After a rewatch, the last play no longer says when the item was first finished.
    pub fn completed(
        completed: bool,
        plays: Option<u32>,
        last_played: Option<crate::Timestamp>,
    ) -> Self {
        Self {
            changed_at: last_played
                .filter(|time| completed && plays.is_none_or(|n| n <= 1) && time.seconds > 0),
            ..Self::new(field::Kind::Completed(()), value::Kind::Flag(completed))
        }
    }

    pub fn confirms(&self, command: &FieldValue) -> bool {
        self.field == command.field
            && self.value == command.value
            && self.confirmed_empty == command.clear
            && self.confirmed_empty == self.value.is_none()
    }

    pub fn empty(field: field::Kind) -> Self {
        Self {
            field: Some(Field::new(field)),
            confirmed_empty: true,
            ..Default::default()
        }
    }
}

impl FieldValue {
    pub fn new(field: field::Kind, value: value::Kind) -> Self {
        Self {
            field: Some(Field::new(field)),
            value: Some(Value { kind: Some(value) }),
            clear: false,
        }
    }

    pub fn clear(field: field::Kind) -> Self {
        Self {
            field: Some(Field::new(field)),
            value: None,
            clear: true,
        }
    }
}
