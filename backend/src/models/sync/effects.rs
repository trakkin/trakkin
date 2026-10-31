use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{Lock, LockMode, Selection, routes::channel};
use crate::models::catalog::{Field, FieldValue, Item, Profile, Status};

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteEffects {
    pub channels: BTreeSet<Selection>,
    pub all_lists: bool,
}

impl WriteEffects {
    pub(crate) fn for_fields(
        profile: Option<&Profile>,
        fields: &[FieldValue],
        create: bool,
    ) -> Self {
        Self::new(
            profile,
            fields.iter().filter_map(|value| channel(&value.field)),
            create,
        )
    }

    pub(crate) fn new(
        profile: Option<&Profile>,
        operations: impl IntoIterator<Item = Selection>,
        create: bool,
    ) -> Self {
        let mut effects = Self::default();
        for operation in operations
            .into_iter()
            .chain(create.then_some(Selection::Status))
        {
            effects.channels.insert(operation);
            if let Some(extra) = profile.and_then(|p| p.write_effects.get(&operation)) {
                effects.channels.extend(&extra.affects);
                effects.all_lists |= extra.affects.contains(&Selection::Membership);
            }
        }
        effects
    }

    fn covers(&self, field: &Field) -> bool {
        match field {
            Field::Membership { .. } => self.all_lists,
            _ => channel(field).is_some_and(|c| self.channels.contains(&c)),
        }
    }

    pub(crate) fn blocked_by_lock(
        &self,
        locks: &[Lock],
        fields: &[FieldValue],
        manual: bool,
    ) -> bool {
        locks.iter().any(|lock| {
            let Some(direct) = fields.iter().find(|value| value.field == lock.value.field) else {
                return self.covers(&lock.value.field);
            };
            !manual
                && (matches!(lock.mode, LockMode::Permanent)
                    || lock
                        .baseline
                        .as_ref()
                        .is_none_or(|baseline| baseline.value == direct.value))
        })
    }

    pub(crate) fn before(&self, item: &Item, fields: &[FieldValue]) -> Vec<FieldValue> {
        let guard_pass = self.channels.iter().any(|c| {
            matches!(
                c,
                Selection::Progress | Selection::Status | Selection::Completions
            )
        });
        let guard_progress = self.channels.contains(&Selection::Status)
            && item
                .state
                .as_ref()
                .is_some_and(|state| state.has_status(Status::Repeating));
        item.state
            .iter()
            .flat_map(|state| &state.fields)
            .filter(|value| {
                self.covers(&value.field)
                    || fields.iter().any(|entry| entry.field == value.field)
                    || (guard_pass && matches!(value.field, Field::Status | Field::Completions))
                    || (guard_progress && matches!(value.field, Field::Progress { .. }))
            })
            .cloned()
            .collect()
    }
}
