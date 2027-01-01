use std::collections::BTreeSet;

use serde::Serialize;
use trakkin_web::PublicUrl;
use utoipa::ToSchema;
use uuid::Uuid;

use super::images::Artwork;
use crate::{
    models::{
        catalog::{
            Channel, ContentAddress, Event, Field, FieldValue, MutationContract, ProgressCounter,
        },
        sync::{
            self, Contributor, FindingSummary, Findings, Lock, PlanCoverage, PolicyDraft, Route,
        },
    },
    storage::sync::{self as runs, ReviewImpact, Run, WriteStatus},
};

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The changes planned for one destination item. A proposal is not proof that the provider applied it."
)]
pub(crate) struct ProposedWrite {
    pub mutation: Option<MutationContract>,
    pub interpretation: String,
    /// The proposed status was inferred from progress.
    pub derived_status: bool,
    pub references: BTreeSet<String>,
    /// ID of the library to update.
    pub destination: Uuid,
    /// The provider key in that destination.
    pub item_key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    /// Destination counters with fractional units, captured when this change was planned.
    pub progress_counters: Vec<ProgressCounter>,
    /// Requested field values. Null requests a clear.
    pub fields: Vec<FieldValue>,
    #[serde(default)]
    /// History occurrences to append.
    pub events: Vec<Event>,
    pub contributors: BTreeSet<Contributor>,
    /// Observed values that must still match when the write is approved.
    pub before: Vec<FieldValue>,
    pub operation: sync::Operation,
    pub origin: sync::WriteOrigin,
    /// All channels the provider may change, including side effects.
    pub effects: BTreeSet<Channel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    /// Locks to save after successful delivery.
    pub locks: Vec<Lock>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A saved route and its scheduling state.")]
pub(crate) struct Policy {
    pub id: Uuid,
    /// Supply this revision when replacing the policy.
    #[schema(minimum = 1)]
    pub revision: i64,
    /// When the next automatic run starts, in Unix milliseconds, if one is waiting.
    pub next_run_at: Option<i64>,
    pub active_run: Option<sync::ActiveRun>,
    pub draft: PolicyDraft,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An unsaved plan based on local observations. No writes have been queued.")]
pub(crate) struct Plan {
    pub writes: Vec<ProposedWrite>,
    /// Counts grouped by reason and library.
    #[schema(value_type = Vec<FindingSummary>)]
    pub findings: Findings,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Run inputs, status, groups and the first page of ungrouped writes.")]
pub(crate) struct RunDetail {
    pub impact: ReviewImpact,
    pub coverage: Option<PlanCoverage>,
    /// Revision of the mapping data used for planning, when recorded.
    pub mapping_revision: Option<String>,
    pub route: Option<Route>,
    pub run: Run,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<WriteGroup>,
    pub writes: Vec<WriteDetail>,
    /// Pass as `cursor` to the run's writes endpoint.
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
    /// The mapping language's name for this step, such as `season` or `chapter`.
    pub axis: String,
    pub value: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Delivery status for one proposed write.")]
pub(crate) struct WriteDetail {
    pub id: Uuid,
    pub artwork: Artwork,

    /// Where the item sits in its title, such as season 1, episode 4. Empty for whole titles.
    pub position: Vec<Coordinate>,
    /// The source's own numbering, if it differs from the destination's.
    pub source_position: Vec<Coordinate>,
    /// Whether this finishes something without saying when.
    pub undated: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    /// What Trakkin has confirmed for each effect of the write.
    pub effect_receipts: Vec<EffectReceipt>,
    /// Use the current attempt number to resolve an uncertain outcome.
    pub attempts: i32,
    /// How Trakkin determined or recorded the outcome.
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
    pub channel: Channel,
    pub field: Option<Field>,
    pub event: Option<String>,
    pub confirmed: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "One page of a run's writes. Keep the same run ID when following `nextCursor`."
)]
pub(crate) struct WritePage {
    pub writes: Vec<WriteDetail>,
    pub next_cursor: Option<Uuid>,
}

impl From<sync::ProposedWrite> for ProposedWrite {
    fn from(source: sync::ProposedWrite) -> Self {
        Self {
            mutation: source.mutation,
            interpretation: source.interpretation,
            derived_status: source.derived_status,
            references: source.references,
            destination: source.destination,
            item_key: source.item_key,
            title: source.title,
            progress_counters: source.progress_counters,
            fields: source.fields,
            events: source.events,
            contributors: source.contributors,
            before: source.before,
            operation: source.operation,
            origin: source.origin,
            effects: source.effects.channels,
            locks: source.locks,
        }
    }
}

impl From<sync::Policy> for Policy {
    fn from(source: sync::Policy) -> Self {
        Self {
            id: source.id,
            revision: source.revision,
            next_run_at: source.next_run_at.map(super::timestamp),
            active_run: source.active_run,
            draft: source.draft,
        }
    }
}

impl From<sync::Plan> for Plan {
    fn from(source: sync::Plan) -> Self {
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
            coverage: source.coverage,
            mapping_revision: source.mapping_revision,
            route: source.route,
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
                source.artwork_library_id,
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
            channel: source.channel,
            field: source.field,
            event: source.event,
            confirmed: source.confirmed,
        }
    }
}

impl WritePage {
    pub(crate) fn from_page(source: runs::WritePage, url: &PublicUrl) -> Self {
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
