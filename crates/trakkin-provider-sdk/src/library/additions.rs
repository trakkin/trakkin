use super::{
    Event, EventPage, Item, ItemPage, Items, Matches, Observation, Profile, Writes, item_result,
    write_result,
};

/// A provider built with a newer SDK can send fields this one doesn't know.
/// Dropping them keeps the rest of its answer usable. Providers still validate their own output.
pub(super) trait Additions {
    fn drop_unknown(&mut self);
}

fn known(observation: &Observation) -> bool {
    observation
        .field
        .as_ref()
        .is_some_and(|field| field.kind.is_some())
        && observation
            .value
            .as_ref()
            .is_none_or(|value| value.kind.is_some())
}

impl Additions for Profile {
    fn drop_unknown(&mut self) {
        for profile in &mut self.capability_profiles {
            profile
                .fields
                .retain(|field| field.field.as_ref().is_some_and(|f| f.kind.is_some()));
        }
    }
}

impl Additions for Item {
    fn drop_unknown(&mut self) {
        if let Some(state) = &mut self.state {
            state.fields.retain(known);
        }
        for addresses in [&mut self.addresses, &mut self.alternates] {
            addresses.retain(|address| address.location.is_some());
        }
    }
}

impl Additions for ItemPage {
    fn drop_unknown(&mut self) {
        self.items.iter_mut().for_each(Item::drop_unknown);
    }
}

impl Additions for Items {
    fn drop_unknown(&mut self) {
        for result in &mut self.items {
            if let Some(item_result::Outcome::Found(item)) = &mut result.outcome {
                item.drop_unknown();
            }
        }
    }
}

impl Additions for Matches {
    fn drop_unknown(&mut self) {
        for item in self.matches.iter_mut().flat_map(|found| &mut found.items) {
            item.drop_unknown();
        }
    }
}

impl Additions for Writes {
    fn drop_unknown(&mut self) {
        use write_result::Outcome;
        for result in &mut self.results {
            if let Some(
                Outcome::Applied(item) | Outcome::Unchanged(item) | Outcome::Conflicted(item),
            ) = &mut result.outcome
            {
                item.drop_unknown();
            }
        }
    }
}

impl Additions for EventPage {
    fn drop_unknown(&mut self) {}
}

impl Additions for Event {
    fn drop_unknown(&mut self) {}
}
