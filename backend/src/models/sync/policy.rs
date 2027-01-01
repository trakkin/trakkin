use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{ActiveRun, Channel, Route};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::catalog::{Field, FieldValue, ItemValue as Value, State, Status},
};

#[derive(Clone, Debug, Deserialize, Serialize, sqlx::FromRow, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Settings for a synchronization policy.")]
pub struct PolicyDraft {
    /// A nonblank name of at most 160 UTF-8 bytes.
    pub name: String,
    /// Allow Trakkin to start runs when a source or mapping changes.
    pub enabled: bool,
    /// Require approval before delivery. Removals, replaced notes and restarted titles always do.
    pub review: bool,
    #[sqlx(json)]
    pub route: Route,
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "`precedence` follows source order. `latest` compares provider change times. `union` combines progress coverage and `merge` combines history events. Ratings also support `maximum` and `unanimous`."
)]
pub enum Resolver {
    Union,
    Precedence,
    Latest,
    Maximum,
    Unanimous,
    Merge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[schema(
    description = "One data channel and the rule for combining its source values. Select each channel at most once."
)]
pub struct ChannelRule {
    pub channel: Channel,
    pub resolver: Resolver,
}

#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Permissions for automatic changes. Omitted options default to false. Progress never decreases within a pass."
)]
pub struct Rules {
    /// Allow a lower repeat count.
    pub decrease_completions: bool,
    /// Allow clearing a completed flag.
    pub remove_completion: bool,
    /// Allow changing a completed status to another status.
    pub regress_status: bool,
    /// Allow a reviewed reset when both catalogs confirm the previous pass and the source starts another.
    pub start_repeats: bool,
    /// Allow a confirmed blank to clear a rating, status, note or date.
    pub clear_values: bool,
    /// Allow a different rating to replace an existing one.
    pub overwrite_ratings: bool,
    /// Allow adding a matched item to the destination library.
    pub create_entries: bool,
    pub review_removals: bool,
    /// Infer a tracking status from progress.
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
            derive_status: true,
        }
    }
}

impl Channel {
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

pub(crate) fn channels() -> Vec<ChannelRule> {
    vec![ChannelRule {
        channel: Channel::Progress,
        resolver: Resolver::Union,
    }]
}

pub(crate) fn validate_route(route: &Route) -> Result<(), ApplicationError> {
    let sources: BTreeSet<_> = route.sources.iter().collect();
    let destinations: BTreeSet<_> = route.destinations.iter().collect();
    if sources.is_empty()
        || destinations.is_empty()
        || sources.len() != route.sources.len()
        || destinations.len() != route.destinations.len()
        || !sources.is_disjoint(&destinations)
    {
        return Err(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "choose distinct sources and destinations",
        ));
    }
    let mut lists = BTreeSet::new();
    if route.memberships.iter().any(|route| {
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
    if route.channels.is_empty() && route.memberships.is_empty()
        || route.channels.iter().any(|selection| {
            !seen.insert(selection.channel)
                || !selection.channel.resolvers().contains(&selection.resolver)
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
