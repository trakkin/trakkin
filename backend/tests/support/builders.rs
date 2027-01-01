use trakkin::models::{
    catalog::{CapabilityProfile, Field, FieldProfile, FieldValue, ItemValue, Selection, State},
    sync::{PreviewRequest, ProgressCounting, Resolver, Rules, Selected},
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

pub fn selected(data: Selection, resolver: Resolver) -> Selected {
    Selected { data, resolver }
}

/// Syncs the progress of some libraries to others.
pub fn request(
    sources: impl Into<Vec<Uuid>>,
    destinations: impl Into<Vec<Uuid>>,
) -> PreviewRequest {
    PreviewRequest {
        sources: sources.into(),
        destinations: destinations.into(),
        progress_counting: ProgressCounting::Contiguous,
        rules: Rules::default(),
        selections: vec![selected(Selection::Progress, Resolver::Union)],
        memberships: Vec::new(),
    }
}
