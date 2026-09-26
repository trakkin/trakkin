use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Selection, SyncRequest};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::{
        catalog::{FieldValue, ItemValue as Value, State},
        schedule::Schedule,
    },
};

#[derive(Clone, Debug, Deserialize, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PolicyDraft {
    pub name: String,
    pub enabled: bool,
    pub review: bool,
    #[sqlx(json)]
    pub schedule: Schedule,
    #[sqlx(json)]
    pub request: SyncRequest,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Policy {
    pub id: Uuid,
    pub revision: i64,
    #[sqlx(default)]
    pub next_run_at: Option<OffsetDateTime>,
    #[sqlx(flatten)]
    pub draft: PolicyDraft,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolver {
    Union,
    Precedence,
    Latest,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Selected {
    pub data: Selection,
    pub resolver: Resolver,
}

pub(crate) fn selections() -> Vec<Selected> {
    vec![Selected {
        data: Selection::Progress,
        resolver: Resolver::Union,
    }]
}

pub(crate) fn validate_request(request: &SyncRequest) -> Result<(), ApplicationError> {
    let sources: BTreeSet<_> = request.sources.iter().collect();
    let destinations: BTreeSet<_> = request.destinations.iter().collect();
    if sources.is_empty()
        || destinations.is_empty()
        || sources.len() != request.sources.len()
        || destinations.len() != request.destinations.len()
        || !sources.is_disjoint(&destinations)
    {
        return Err(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "choose distinct sources and destinations",
        ));
    }
    let mut seen = BTreeSet::new();
    if request.selections.is_empty()
        || request
            .selections
            .iter()
            .any(|selection| !seen.insert(selection.data))
    {
        return Err(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "invalid synchronization selection",
        ));
    }
    Ok(())
}

// Progress never goes back.
pub(crate) fn advances(state: Option<&State>, next: &FieldValue) -> bool {
    match (
        state.and_then(|state| state.value(&next.field)),
        &next.value,
    ) {
        (Some(Value::Count(old)), Value::Count(new)) => old < new,
        (Some(old), new) => old != new,
        (None, _) => true,
    }
}
