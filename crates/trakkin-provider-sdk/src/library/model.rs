use std::num::NonZeroU32;

use super::{
    ContentAddress, Failure, Field, FieldProfile, FieldValue, Item, ItemResult, ListProfile, Match,
    Observation, ProgressCounter, Result, Signal, Value, WriteResult, content_address::Location,
    field, item_result, validation, value, write_result,
};
use crate::{Timestamp, codec::Wire, common::ValidationError};

impl ContentAddress {
    pub fn reference(reference: impl Into<String>) -> Self {
        Self {
            location: Some(Location::Reference(reference.into())),
        }
    }

    pub fn selection(selection: impl Into<String>) -> Self {
        Self {
            location: Some(Location::Selection(selection.into())),
        }
    }

    pub fn counter(
        reference: impl Into<String>,
        axis: impl Into<String>,
        field: impl Into<String>,
    ) -> Self {
        Self::scaled_counter(reference, axis, field, NonZeroU32::MIN)
    }

    pub fn scaled_counter(
        reference: impl Into<String>,
        axis: impl Into<String>,
        field: impl Into<String>,
        ticks_per_unit: NonZeroU32,
    ) -> Self {
        Self {
            location: Some(Location::Counter(ProgressCounter {
                reference: reference.into(),
                axis: axis.into(),
                field: field.into(),
                ticks_per_unit: ticks_per_unit.get(),
            })),
        }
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
        let (items, failure) = match result {
            Ok(items) => (items, None),
            Err(error) => (Vec::new(), Some(error.into_wire())),
        };
        Self {
            reference,
            items,
            failure,
        }
    }
}

impl FieldProfile {
    pub fn membership(key: impl Into<String>, list: ListProfile, writable: bool) -> Self {
        Self {
            field: Some(Field::new(field::Kind::Membership(key.into()))),
            list: Some(list),
            writable,
            ..Self::default()
        }
    }
}

impl Signal {
    pub fn validate(&self) -> std::result::Result<(), ValidationError> {
        validation::signal(self)
    }
}

impl Field {
    pub fn new(kind: field::Kind) -> Self {
        Self { kind: Some(kind) }
    }
}

impl Observation {
    pub fn new(field: field::Kind, value: value::Kind) -> Self {
        Self {
            field: Some(Field::new(field)),
            value: Some(Value { kind: Some(value) }),
            ..Self::default()
        }
    }

    pub fn empty(field: field::Kind) -> Self {
        Self {
            field: Some(Field::new(field)),
            confirmed_empty: true,
            ..Self::default()
        }
    }

    pub fn membership(key: impl Into<String>, member: bool) -> Self {
        Self::new(
            field::Kind::Membership(key.into()),
            value::Kind::Flag(member),
        )
    }

    /// Reports whether an item was finished, dated by its last play if that was the only one.
    /// After a rewatch, the last play no longer says when the item was first finished.
    pub fn completed(completed: bool, plays: Option<u32>, last_played: Option<Timestamp>) -> Self {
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

impl WriteResult {
    fn new(item: String, outcome: write_result::Outcome) -> Self {
        Self {
            item,
            outcome: Some(outcome),
            native_event_id: None,
        }
    }

    pub fn applied(item: Item) -> Self {
        Self::new(item.key.clone(), write_result::Outcome::Applied(item))
    }

    pub fn unchanged(item: Item) -> Self {
        Self::new(item.key.clone(), write_result::Outcome::Unchanged(item))
    }

    pub fn conflicted(item: Item) -> Self {
        Self::new(item.key.clone(), write_result::Outcome::Conflicted(item))
    }

    pub fn rejected(item: String, failure: Failure) -> Self {
        Self::new(item, write_result::Outcome::Rejected(failure.into_wire()))
    }

    pub fn uncertain(item: String, failure: Failure) -> Self {
        Self::new(item, write_result::Outcome::Uncertain(failure.into_wire()))
    }
}
