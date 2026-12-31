use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use trakkin_web::PublicUrl;
use utoipa::ToSchema;
use uuid::Uuid;

use super::catalog::{
    Event, FieldValue, MutationContract, ProgressCounter, RatingScale, Selection,
};
use super::images::Artwork;
use crate::{
    models::{
        catalog::{ContentAddress, Field},
        schedule,
        sync::{self, LockMode},
    },
    services::sync::{self as service, FindingSummary, Findings},
    storage::sync::{self as runs, ReviewImpact, Run, WriteStatus},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "For completed episodes 1, 2 and 5, `contiguous` reports 2, `highest` reports 5 and `cumulative` reports 3."
)]
pub(crate) enum ProgressCounting {
    #[default]
    Contiguous,
    Highest,
    Cumulative,
}

#[derive(Clone, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "The route and rules to evaluate. Source and destination lists must be nonempty and cannot overlap.",
    examples(
        json!({
            "sources": ["3b9384a5-65f5-4486-adde-dac0bc95177a"],
            "destinations": ["72cb280d-50f9-445b-92e6-d54f21386d11"],
            "selections": [{"data": "progress", "resolver": "union"}]
        })
    )
)]
pub(crate) struct PreviewRequest {
    #[doc = "Distinct source UUIDs in precedence order."]
    #[schema(min_items = 1)]
    pub sources: Vec<Uuid>,
    #[doc = "Distinct library UUIDs that would receive the changes."]
    #[schema(min_items = 1)]
    pub destinations: Vec<Uuid>,
    #[serde(default)]
    pub progress_counting: ProgressCounting,
    #[serde(default)]
    pub rules: Rules,
    #[serde(default = "default_selections")]
    #[doc = "Defaults to progress with the union resolver. Use an empty array to sync only lists."]
    pub selections: Vec<Selected>,
    #[serde(default)]
    pub memberships: Vec<MembershipRoute>,
}

#[derive(Clone, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Copy additions between two declared lists. Mirroring also proposes removals when the source explicitly confirms absence."
)]
pub(crate) struct MembershipRoute {
    pub source: Uuid,
    pub source_list: String,
    pub destination: Uuid,
    pub destination_list: String,
    #[serde(default)]
    pub mirror: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A source observation used to plan a write.")]
pub(crate) struct Contributor {
    pub source: Uuid,
    pub item_key: String,
    #[doc = "When the provider says the field changed, in Unix milliseconds."]
    pub changed_at: Option<i64>,
    pub observation: Option<FieldValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_counter: Option<Box<ProgressCounter>>,
    pub scale: Option<RatingScale>,
    #[doc = "The field this observation helped determine."]
    pub destination_field: Option<Field>,
    #[doc = "The rating was rounded to a step on the destination scale."]
    pub rounded: bool,
    #[doc = "The identifier from another namespace that matched the source item to this destination, when its own identifiers did not."]
    pub matched_via: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "`check_again` requests another read of the destination. `acknowledge` leaves the outcome unknown. Neither authorizes a retry."
)]
pub(crate) enum AttemptAction {
    CheckAgain,
    Acknowledge,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Protects an observed value on a destination item from synchronization.")]
pub(crate) struct Lock {
    pub item_key: String,
    pub mode: LockMode,
    #[doc = "The destination value to keep."]
    pub value: FieldValue,
    #[doc = "The source value at the time of the lock. A temporary lock stops blocking when that value changes."]
    pub baseline: Option<FieldValue>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The changes planned for one destination item. A proposal is not proof that the provider applied it."
)]
pub(crate) struct ProposedWrite {
    pub mutation: Option<MutationContract>,
    pub interpretation: String,
    #[doc = "The proposed status was inferred from progress."]
    pub derived_status: bool,
    pub references: BTreeSet<String>,
    #[doc = "ID of the library to update."]
    pub destination: Uuid,
    #[doc = "The provider key in that destination."]
    pub item_key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[doc = "Destination counters with fractional units, captured when this change was planned."]
    pub progress_counters: Vec<ProgressCounter>,
    #[doc = "Requested field values. Null requests a clear."]
    pub fields: Vec<FieldValue>,
    #[serde(default)]
    #[doc = "History occurrences to append."]
    pub events: Vec<Event>,
    pub contributors: BTreeSet<Contributor>,
    #[doc = "Observed values that must still match when the write is approved."]
    pub before: Vec<FieldValue>,
    pub operation: sync::Operation,
    pub origin: sync::WriteOrigin,
    #[doc = "All channels the provider may change, including side effects."]
    pub effects: BTreeSet<Selection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[doc = "Locks to save after successful delivery."]
    pub locks: Vec<Lock>,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(
    description = "The number of catalog items evaluated and whether planning was restricted to changed groups."
)]
pub(crate) struct PlanCoverage {
    pub items: usize,
    pub incremental: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Settings for a synchronization policy.")]
pub(crate) struct PolicyDraft {
    #[doc = "A nonblank name of at most 160 UTF-8 bytes."]
    pub name: String,
    #[doc = "Allow Trakkin to start runs in response to changes or the configured timer."]
    pub enabled: bool,
    #[doc = "Require approval before delivery. Removals, replaced notes and restarted titles always do."]
    pub review: bool,
    pub schedule: Schedule,
    pub request: PreviewRequest,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A saved route and its scheduling state.")]
pub(crate) struct Policy {
    pub id: Uuid,
    #[doc = "Supply this revision when replacing the policy."]
    #[schema(minimum = 1)]
    pub revision: i64,
    #[doc = "Next pending or scheduled run time in Unix milliseconds, if known."]
    pub next_run_at: Option<i64>,
    pub active_run: Option<sync::ActiveRun>,
    pub draft: PolicyDraft,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "`precedence` follows source order. `latest` compares provider change times. `union` combines progress coverage and `merge` combines history events. Ratings also support `maximum` and `unanimous`."
)]
pub(crate) enum Resolver {
    Union,
    Precedence,
    Latest,
    Maximum,
    Unanimous,
    Merge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[schema(
    description = "One data channel and the rule for combining its source values. Select each channel at most once."
)]
pub(crate) struct Selected {
    pub data: Selection,
    pub resolver: Resolver,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, ToSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Permissions for automatic changes. Omitted options default to false. Progress never decreases within a pass."
)]
pub(crate) struct Rules {
    #[doc = "Allow a lower repeat count."]
    pub decrease_completions: bool,
    #[doc = "Allow clearing a completed flag."]
    pub remove_completion: bool,
    #[doc = "Allow changing a completed status to another status."]
    pub regress_status: bool,
    #[doc = "Allow a reviewed reset when both catalogs confirm the previous pass and the source starts another."]
    pub start_repeats: bool,
    #[doc = "Allow a confirmed blank to clear a rating, status, note or date."]
    pub clear_values: bool,
    #[doc = "Allow a different rating to replace an existing one."]
    pub overwrite_ratings: bool,
    #[doc = "Allow adding a matched item to the destination library."]
    pub create_entries: bool,
    pub review_removals: bool,
    #[doc = "Infer a tracking status from progress."]
    pub derive_status: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[schema(
    description = "`manual` sets no timer. For `cron`, use five fields in UTC: minute, hour, day of month, month and day of week.",
    examples(json!({"kind": "cron", "expression": "0 6 * * 1-5"}))
)]
pub(crate) enum Schedule {
    #[default]
    Manual,
    Cron {
        expression: String,
    },
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "A manual change to one tracked item.",
    examples(
        json!({
            "fields": [
                {
                    "field": {"kind": "progress", "axis": "episode"},
                    "value": {"kind": "count", "value": 5}
                }
            ]
        }),
        json!({"fields": [{"field": {"kind": "rating"}, "value": null}]})
    )
)]
pub(crate) struct Edit {
    #[doc = "Supply 1 to 20 distinct writable fields without `changedAt`. Omitted fields are left alone."]
    #[schema(min_items = 1, max_items = 20)]
    pub fields: Vec<FieldValue>,
    #[doc = "Protect the edited fields from synchronization after the write succeeds."]
    pub lock: Option<LockMode>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An unsaved plan based on local observations. No writes have been queued.")]
pub(crate) struct Preview {
    pub writes: Vec<ProposedWrite>,
    #[doc = "Counts grouped by reason and library."]
    #[schema(value_type = Vec<FindingSummary>)]
    pub findings: Findings,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Run inputs, status, groups and the first page of ungrouped writes.")]
pub(crate) struct RunDetail {
    pub impact: ReviewImpact,
    pub coverage: Option<PlanCoverage>,
    #[doc = "Revision of the mapping data used for planning, when recorded."]
    pub mapping_revision: Option<String>,
    pub request: Option<PreviewRequest>,
    pub run: Run,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<WriteGroup>,
    pub writes: Vec<WriteDetail>,
    #[doc = "Pass as `cursor` to the run's writes endpoint."]
    pub next_write_cursor: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WriteGroup {
    pub destination: Uuid,
    pub parent: String,
    pub title: String,
    pub artwork: Artwork,
    pub count: i64,
    pub pending: i64,
    pub attention: i64,
    pub entries: i64,
}

#[derive(Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "One step of a position within a title.")]
pub(crate) struct Coordinate {
    #[doc = "The mapping language's name for this step, such as `season` or `chapter`."]
    pub axis: String,
    pub value: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Delivery status for one proposed write.")]
pub(crate) struct WriteDetail {
    pub id: Uuid,
    pub artwork: Artwork,

    #[doc = "Where the item sits in its title, such as season 1, episode 4. Empty for whole titles."]
    pub position: Vec<Coordinate>,
    #[doc = "The source's own numbering, if it differs from the destination's."]
    pub source_position: Vec<Coordinate>,
    #[doc = "Whether this finishes something without saying when."]
    pub undated: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[doc = "What Trakkin has confirmed for each effect of the write."]
    pub effect_receipts: Vec<EffectReceipt>,
    #[doc = "Use the current attempt number to resolve an uncertain outcome."]
    pub attempts: i32,
    #[doc = "How Trakkin determined or recorded the outcome."]
    pub resolution: Option<String>,
    pub outcome: Option<String>,

    pub document: ProposedWrite,
    pub status: WriteStatus,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Whether one field change or history event was confirmed. Other effects of the same write can still be unknown."
)]
pub(crate) struct EffectReceipt {
    pub channel: Selection,
    pub field: Option<Field>,
    pub event: Option<String>,
    pub confirmed: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "One page of a run's writes. Keep the same run ID when following `nextCursor`."
)]
pub(crate) struct WritesPage {
    pub writes: Vec<WriteDetail>,
    pub next_cursor: Option<Uuid>,
}

fn default_selections() -> Vec<Selected> {
    sync::policy::selections()
        .into_iter()
        .map(Into::into)
        .collect()
}

impl From<sync::ProgressCounting> for ProgressCounting {
    fn from(source: sync::ProgressCounting) -> Self {
        match source {
            sync::ProgressCounting::Contiguous => Self::Contiguous,
            sync::ProgressCounting::Highest => Self::Highest,
            sync::ProgressCounting::Cumulative => Self::Cumulative,
        }
    }
}

impl From<ProgressCounting> for sync::ProgressCounting {
    fn from(source: ProgressCounting) -> Self {
        match source {
            ProgressCounting::Contiguous => Self::Contiguous,
            ProgressCounting::Highest => Self::Highest,
            ProgressCounting::Cumulative => Self::Cumulative,
        }
    }
}

impl From<sync::MembershipRoute> for MembershipRoute {
    fn from(route: sync::MembershipRoute) -> Self {
        Self {
            source: route.source,
            source_list: route.source_list,
            destination: route.destination,
            destination_list: route.destination_list,
            mirror: route.mirror,
        }
    }
}

impl From<MembershipRoute> for sync::MembershipRoute {
    fn from(route: MembershipRoute) -> Self {
        Self {
            source: route.source,
            source_list: route.source_list,
            destination: route.destination,
            destination_list: route.destination_list,
            mirror: route.mirror,
        }
    }
}

impl From<sync::PreviewRequest> for PreviewRequest {
    fn from(source: sync::PreviewRequest) -> Self {
        Self {
            sources: source.sources,
            destinations: source.destinations,
            progress_counting: source.progress_counting.into(),
            rules: source.rules.into(),
            selections: source.selections.into_iter().map(Into::into).collect(),
            memberships: source.memberships.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<PreviewRequest> for sync::PreviewRequest {
    fn from(source: PreviewRequest) -> Self {
        Self {
            sources: source.sources,
            destinations: source.destinations,
            progress_counting: source.progress_counting.into(),
            rules: source.rules.into(),
            selections: source.selections.into_iter().map(Into::into).collect(),
            memberships: source.memberships.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<sync::Contributor> for Contributor {
    fn from(source: sync::Contributor) -> Self {
        Self {
            source: source.source,
            item_key: source.item_key,
            changed_at: source.changed_at,
            observation: source.observation.map(Into::into),
            progress_counter: source
                .progress_counter
                .map(|value| Box::new((*value).into())),
            scale: source.scale.map(Into::into),
            destination_field: source.destination_field,
            rounded: source.rounded,
            matched_via: source.matched_via,
        }
    }
}

impl From<AttemptAction> for sync::AttemptAction {
    fn from(source: AttemptAction) -> Self {
        match source {
            AttemptAction::CheckAgain => Self::CheckAgain,
            AttemptAction::Acknowledge => Self::Acknowledge,
        }
    }
}

impl From<sync::Lock> for Lock {
    fn from(source: sync::Lock) -> Self {
        Self {
            item_key: source.item_key,
            mode: source.mode,
            value: source.value.into(),
            baseline: source.baseline.map(Into::into),
        }
    }
}

impl From<sync::ProposedWrite> for ProposedWrite {
    fn from(source: sync::ProposedWrite) -> Self {
        Self {
            mutation: source.mutation.map(Into::into),
            interpretation: source.interpretation,
            derived_status: source.derived_status,
            references: source.references,
            destination: source.destination,
            item_key: source.item_key,
            title: source.title,
            progress_counters: source
                .progress_counters
                .into_iter()
                .map(Into::into)
                .collect(),
            fields: source.fields.into_iter().map(Into::into).collect(),
            events: source.events.into_iter().map(Into::into).collect(),
            contributors: source.contributors.into_iter().map(Into::into).collect(),
            before: source.before.into_iter().map(Into::into).collect(),
            operation: source.operation,
            origin: source.origin,
            effects: source
                .effects
                .channels
                .into_iter()
                .map(Into::into)
                .collect(),
            locks: source.locks.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<sync::PlanCoverage> for PlanCoverage {
    fn from(source: sync::PlanCoverage) -> Self {
        Self {
            items: source.items,
            incremental: source.incremental,
        }
    }
}

impl From<sync::PolicyDraft> for PolicyDraft {
    fn from(source: sync::PolicyDraft) -> Self {
        Self {
            name: source.name,
            enabled: source.enabled,
            review: source.review,
            schedule: source.schedule.into(),
            request: source.request.into(),
        }
    }
}

impl From<PolicyDraft> for sync::PolicyDraft {
    fn from(source: PolicyDraft) -> Self {
        Self {
            name: source.name,
            enabled: source.enabled,
            review: source.review,
            schedule: source.schedule.into(),
            request: source.request.into(),
        }
    }
}

impl From<sync::Policy> for Policy {
    fn from(source: sync::Policy) -> Self {
        Self {
            id: source.id,
            revision: source.revision,
            next_run_at: source
                .next_run_at
                .map(|time| (time.unix_timestamp_nanos() / 1_000_000) as i64),
            active_run: source.active_run,
            draft: source.draft.into(),
        }
    }
}

impl From<sync::Resolver> for Resolver {
    fn from(source: sync::Resolver) -> Self {
        match source {
            sync::Resolver::Union => Self::Union,
            sync::Resolver::Precedence => Self::Precedence,
            sync::Resolver::Latest => Self::Latest,
            sync::Resolver::Maximum => Self::Maximum,
            sync::Resolver::Unanimous => Self::Unanimous,
            sync::Resolver::Merge => Self::Merge,
        }
    }
}

impl From<Resolver> for sync::Resolver {
    fn from(source: Resolver) -> Self {
        match source {
            Resolver::Union => Self::Union,
            Resolver::Precedence => Self::Precedence,
            Resolver::Latest => Self::Latest,
            Resolver::Maximum => Self::Maximum,
            Resolver::Unanimous => Self::Unanimous,
            Resolver::Merge => Self::Merge,
        }
    }
}

impl From<sync::Selected> for Selected {
    fn from(source: sync::Selected) -> Self {
        Self {
            data: source.data.into(),
            resolver: source.resolver.into(),
        }
    }
}

impl From<Selected> for sync::Selected {
    fn from(source: Selected) -> Self {
        Self {
            data: source.data.into(),
            resolver: source.resolver.into(),
        }
    }
}

impl From<sync::Rules> for Rules {
    fn from(source: sync::Rules) -> Self {
        Self {
            decrease_completions: source.decrease_completions,
            remove_completion: source.remove_completion,
            regress_status: source.regress_status,
            start_repeats: source.start_repeats,
            clear_values: source.clear_values,
            overwrite_ratings: source.overwrite_ratings,
            create_entries: source.create_entries,
            review_removals: source.review_removals,
            derive_status: source.derive_status,
        }
    }
}

impl From<Rules> for sync::Rules {
    fn from(source: Rules) -> Self {
        Self {
            decrease_completions: source.decrease_completions,
            remove_completion: source.remove_completion,
            regress_status: source.regress_status,
            start_repeats: source.start_repeats,
            clear_values: source.clear_values,
            overwrite_ratings: source.overwrite_ratings,
            create_entries: source.create_entries,
            review_removals: source.review_removals,
            derive_status: source.derive_status,
        }
    }
}

impl From<schedule::Schedule> for Schedule {
    fn from(source: schedule::Schedule) -> Self {
        match source {
            schedule::Schedule::Manual => Self::Manual,
            schedule::Schedule::Cron { expression } => Self::Cron { expression },
        }
    }
}

impl From<Schedule> for schedule::Schedule {
    fn from(source: Schedule) -> Self {
        match source {
            Schedule::Manual => Self::Manual,
            Schedule::Cron { expression } => Self::Cron { expression },
        }
    }
}

impl From<Edit> for service::Edit {
    fn from(source: Edit) -> Self {
        Self {
            fields: source.fields.into_iter().map(Into::into).collect(),
            lock: source.lock,
        }
    }
}

impl From<service::Preview> for Preview {
    fn from(source: service::Preview) -> Self {
        Self {
            writes: source.writes.into_iter().map(Into::into).collect(),
            findings: source.findings,
        }
    }
}

impl RunDetail {
    pub(crate) fn from_run(source: runs::RunDetail, url: &PublicUrl) -> Self {
        Self {
            impact: source.impact,
            coverage: source.coverage.map(Into::into),
            mapping_revision: source.mapping_revision,
            request: source.request.map(Into::into),
            run: source.run,
            groups: source
                .groups
                .into_iter()
                .map(|group| WriteGroup {
                    artwork: Artwork::from_item(
                        &group.artwork,
                        group.destination,
                        &group.artwork_item_key,
                        url,
                    ),
                    destination: group.destination,
                    parent: group.parent,
                    title: group.title,
                    count: group.count,
                    pending: group.pending,
                    attention: group.attention,
                    entries: group.entries,
                })
                .collect(),
            writes: source
                .writes
                .into_iter()
                .map(|write| WriteDetail::from_write(write, url))
                .collect(),
            next_write_cursor: source.next_write_cursor,
        }
    }
}

fn position(addresses: &[ContentAddress]) -> Vec<Coordinate> {
    addresses
        .iter()
        .find_map(ContentAddress::position)
        .into_iter()
        .flatten()
        .map(|(axis, value)| Coordinate { axis, value })
        .collect()
}

impl WriteDetail {
    fn from_write(source: runs::WriteDetail, url: &PublicUrl) -> Self {
        let position = self::position(&source.addresses);
        let mut source_position = self::position(&source.source_addresses);
        if source_position.iter().all(|step| position.contains(step)) {
            source_position.clear();
        }
        Self {
            position,
            source_position,
            undated: source.document.undated(),
            id: source.id,
            artwork: Artwork::from_item(
                &source.artwork,
                source.artwork_source_id,
                &source.artwork_item_key,
                url,
            ),
            effect_receipts: source.effect_receipts.into_iter().map(Into::into).collect(),
            attempts: source.attempts,
            resolution: source.resolution,
            outcome: source.outcome,
            document: source.document.into(),
            status: source.status,
            error: source.error,
        }
    }
}

impl From<runs::EffectReceipt> for EffectReceipt {
    fn from(source: runs::EffectReceipt) -> Self {
        Self {
            channel: source.channel.into(),
            field: source.field,
            event: source.event,
            confirmed: source.confirmed,
        }
    }
}

impl WritesPage {
    pub(crate) fn from_page(source: runs::WritesPage, url: &PublicUrl) -> Self {
        Self {
            writes: source
                .writes
                .into_iter()
                .map(|write| WriteDetail::from_write(write, url))
                .collect(),
            next_cursor: source.next_cursor,
        }
    }
}
