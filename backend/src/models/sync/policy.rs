use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{ActiveRun, PreviewRequest, Selection};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::{
        catalog::{Field, FieldValue, ItemValue as Value, State, Status},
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
    pub request: PreviewRequest,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct Policy {
    pub id: Uuid,
    pub revision: i64,
    #[sqlx(default)]
    pub next_run_at: Option<OffsetDateTime>,
    #[sqlx(default, json(nullable))]
    pub active_run: Option<ActiveRun>,
    #[sqlx(flatten)]
    pub draft: PolicyDraft,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolver {
    Union,
    Precedence,
    Latest,
    Maximum,
    Unanimous,
    Merge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Selected {
    pub data: Selection,
    pub resolver: Resolver,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Rules {
    pub decrease_completions: bool,
    pub remove_completion: bool,
    pub regress_status: bool,
    pub start_repeats: bool,
    pub clear_values: bool,
    pub overwrite_ratings: bool,
    pub create_entries: bool,
    pub review_removals: bool,
    pub derive_status: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            decrease_completions: false,
            remove_completion: false,
            regress_status: false,
            start_repeats: false,
            clear_values: false,
            overwrite_ratings: false,
            create_entries: true,
            review_removals: false,
            derive_status: false,
        }
    }
}

impl Selection {
    pub(crate) fn can_create_entry(self) -> bool {
        self != Self::Notes
    }

    pub(crate) fn operations(self, rules: &Rules) -> BTreeSet<Self> {
        let mut operations = BTreeSet::from([self]);
        if rules.create_entries && self.can_create_entry()
            || rules.derive_status && self == Self::Progress
        {
            operations.insert(Self::Status);
        }
        operations
    }

    pub(crate) fn resolvers(self) -> &'static [Resolver] {
        use Resolver::*;
        match self {
            Self::Progress => &[Union, Precedence, Latest],
            Self::Rating => &[Precedence, Latest, Maximum, Unanimous],
            Self::Status => &[Precedence, Latest, Unanimous],
            Self::Notes => &[Unanimous, Precedence],
            Self::Membership => &[],
            Self::Dates => &[Precedence, Latest],
            Self::Completions => &[Maximum, Precedence],
            Self::History => &[Merge],
        }
    }
}

pub(crate) fn selections() -> Vec<Selected> {
    vec![Selected {
        data: Selection::Progress,
        resolver: Resolver::Union,
    }]
}

pub(crate) fn validate_request(request: &PreviewRequest) -> Result<(), ApplicationError> {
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
    let mut lists = BTreeSet::new();
    if request.memberships.iter().any(|route| {
        !sources.contains(&route.source)
            || !destinations.contains(&route.destination)
            || route.source_list.trim().is_empty()
            || route.destination_list.trim().is_empty()
            || !lists.insert((route.destination, &route.destination_list))
    }) {
        return Err(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "Choose a source and destination list for each route and use each destination list only once",
        ));
    }
    let mut seen = BTreeSet::new();
    if request.selections.is_empty() && request.memberships.is_empty()
        || request.selections.iter().any(|selection| {
            !seen.insert(selection.data)
                || !selection.data.resolvers().contains(&selection.resolver)
        })
    {
        return Err(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "invalid synchronization selection or resolver",
        ));
    }
    Ok(())
}

pub(crate) fn allowed(
    rules: &Rules,
    state: Option<&State>,
    next: &FieldValue,
    starting_repeat: bool,
) -> bool {
    let reset = starting_repeat
        && rules.start_repeats
        && state.is_some_and(|s| {
            s.tracked && s.has_status(Status::Completed) && s.completed_passes().is_some()
        });
    let observed = state.and_then(|state| state.value(&next.field));
    if next.field == Field::Note && observed.is_none() {
        return false;
    }
    let current = observed.and_then(Option::as_ref);
    match (&next.field, current, next.value.as_ref()) {
        (Field::Status, _, Some(Value::Status(Status::Repeating))) => reset,
        (Field::Progress { .. }, Some(Value::Count(old)), Some(Value::Count(new))) if new < old => {
            reset
        }
        (Field::Completions, Some(Value::Count(old)), Some(Value::Count(new))) if new < old => {
            rules.decrease_completions
        }
        (
            Field::Note | Field::Rating | Field::Status | Field::Started | Field::Finished,
            Some(_),
            None,
        ) => rules.clear_values,
        (_, _, None) => false,
        (Field::Completed, Some(Value::Flag(true)), Some(Value::Flag(false))) => {
            rules.remove_completion
        }
        (_, Some(Value::Status(Status::Completed)), Some(Value::Status(new)))
            if *new != Status::Completed =>
        {
            rules.regress_status
        }
        (_, Some(Value::Rating(old)), Some(Value::Rating(new))) if old != new => {
            rules.overwrite_ratings
        }
        _ => true,
    }
}
