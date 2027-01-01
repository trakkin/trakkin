use std::collections::{BTreeMap, BTreeSet};

use super::{Channel, Field, Item, Resolution, Route, Status, Uuid, Value};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Pass {
    Ordinary,
    Start,
    Continue,
    Finish,
    Blocked,
}

pub(super) fn repeating(item: &Item) -> bool {
    item.state
        .as_ref()
        .is_some_and(|state| state.has_status(Status::Repeating))
}

impl Pass {
    pub fn select(route: &Route, destination: &Item, matches: &[(Uuid, &Item)]) -> Self {
        if !repeating(destination) && !matches.iter().any(|(_, item)| repeating(item)) {
            return Self::Ordinary;
        }
        let [(_, source)] = matches else {
            return Self::Blocked;
        };
        let (Some(from), Some(to)) = (
            source.state.as_ref(),
            destination.state.as_ref().filter(|s| s.tracked),
        ) else {
            return Self::Blocked;
        };
        let (Some(input), Some(current)) = (from.completed_passes(), to.completed_passes()) else {
            return Self::Blocked;
        };
        let selected = |channel| route.channels.iter().any(|s| s.channel == channel);
        if repeating(source) && repeating(destination) && input == current {
            return Self::Continue;
        }
        if !selected(Channel::Progress) || !selected(Channel::Status) {
            return Self::Blocked;
        }
        if repeating(source)
            && to.has_status(Status::Completed)
            && input == current
            && route.rules.start_repeats
        {
            return Self::Start;
        }
        if from.has_status(Status::Completed)
            && repeating(destination)
            && current.checked_add(1) == Some(input)
            && selected(Channel::Completions)
        {
            return Self::Finish;
        }
        Self::Blocked
    }

    pub fn uses_repeat_progress(self) -> bool {
        matches!(self, Self::Start | Self::Continue)
    }

    pub fn blocks(self, selection: Channel) -> bool {
        self == Self::Blocked
            && matches!(
                selection,
                Channel::Progress | Channel::Status | Channel::Completions
            )
    }

    pub fn required(
        self,
        destination: &Item,
        decisions: &BTreeMap<Field, Resolution>,
    ) -> Option<BTreeSet<Field>> {
        if !matches!(self, Self::Start | Self::Finish) {
            return Some(BTreeSet::new());
        }
        let current = destination.state.as_ref()?;
        for counter in destination.counters() {
            let field = Field::Progress {
                axis: counter.field.clone(),
            };
            if !matches!(current.value(&field)?, Some(Value::Count(_))) {
                return None;
            }
        }
        let mut required = BTreeSet::from([Field::Status]);
        let Some(Resolution::Known(status)) = decisions.get(&Field::Status) else {
            return None;
        };
        let expected = if self == Self::Start {
            Status::Repeating
        } else {
            Status::Completed
        };
        if status.value.value != Some(Value::Status(expected)) {
            return None;
        }
        if self == Self::Finish {
            let Some(Resolution::Known(total)) = decisions.get(&Field::Completions) else {
                return None;
            };
            if total.value.value != Some(Value::Count(current.completed_passes()?.checked_add(1)?))
            {
                return None;
            }
            required.insert(Field::Completions);
        }
        for value in &current.fields {
            if !matches!(value.field, Field::Progress { .. }) {
                continue;
            }
            let Some(Resolution::Known(next)) = decisions.get(&value.field) else {
                return None;
            };
            if !matches!(next.value.value, Some(Value::Count(_))) {
                return None;
            }
            if next.value.value != value.value {
                required.insert(value.field.clone());
            }
        }
        (required.len() > 1).then_some(required)
    }
}
