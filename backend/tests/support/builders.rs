use trakkin::models::{
    catalog::{CapabilityProfile, Channel, Field, FieldProfile, FieldValue, ItemValue, State},
    sync::{ChannelRule, ProgressCounting, Resolver, Route, Rules},
};
use uuid::Uuid;

/// A value without the time it changed.
pub fn value(field: Field, value: impl Into<Option<ItemValue>>) -> FieldValue {
    FieldValue {
        field,
        value: value.into(),
        changed_at: None,
    }
}

pub fn tracked(fields: Vec<FieldValue>) -> State {
    State {
        tracked: true,
        fields,
        revision: None,
    }
}

pub fn capability(field: Field, writable: bool) -> FieldProfile {
    FieldProfile {
        field,
        writable,
        clearable: false,
        list: None,
        note_limit: None,
        scale: None,
    }
}

/// The fields of one kind of item, which can't be created, removed or played.
pub fn capabilities(id: &str, fields: Vec<FieldProfile>) -> CapabilityProfile {
    CapabilityProfile {
        id: id.into(),
        fields,
        creatable: false,
        removable: false,
        append_history: false,
    }
}

pub fn selected(data: Channel, resolver: Resolver) -> ChannelRule {
    ChannelRule {
        channel: data,
        resolver,
    }
}

/// Syncs the progress of some libraries to others.
pub fn route(sources: impl Into<Vec<Uuid>>, destinations: impl Into<Vec<Uuid>>) -> Route {
    Route {
        sources: sources.into(),
        destinations: destinations.into(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules::default(),
        channels: vec![selected(Channel::Progress, Resolver::Union)],
        memberships: Vec::new(),
    }
}
