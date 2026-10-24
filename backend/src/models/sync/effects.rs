use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{Selection, routes::channel};
use crate::models::catalog::{Field, FieldValue, Item, Profile};

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteEffects {
    pub channels: BTreeSet<Selection>,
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
            }
        }
        effects
    }

    fn covers(&self, field: &Field) -> bool {
        channel(field).is_some_and(|c| self.channels.contains(&c))
    }

    pub(crate) fn before(&self, item: &Item, fields: &[FieldValue]) -> Vec<FieldValue> {
        item.state
            .iter()
            .flat_map(|state| &state.fields)
            .filter(|value| {
                self.covers(&value.field) || fields.iter().any(|entry| entry.field == value.field)
            })
            .cloned()
            .collect()
    }
}
