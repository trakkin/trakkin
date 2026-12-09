use std::collections::BTreeMap;

use serde::Serialize;
use trakkin_provider_sdk::common::Key;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    catalog::{Artwork, Event, FieldValue, ProgressCounter},
    sync::ProposedWrite,
};
use crate::{
    services::sync::FindingSummary,
    storage::{
        activity,
        sync::{RunStatus, RunTrigger},
    },
};

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A single entry in the workspace timeline.")]
pub(crate) struct Activity {
    pub id: Uuid,
    pub kind: String,
    pub status: String,
    pub source_id: Option<Uuid>,
    pub source_name: Option<String>,
    pub connection_id: Option<Uuid>,
    pub connection_name: Option<String>,

    pub connection_icon: Option<Key>,
    pub item_key: Option<String>,
    #[doc = "Key of the item that supplies the artwork. It can be an ancestor of the affected item."]
    pub artwork_item_key: Option<String>,

    pub artwork: Vec<Artwork>,
    pub run_id: Option<Uuid>,
    #[doc = "The individual write behind this event, when applicable."]
    pub write_id: Option<Uuid>,
    pub title: String,
    pub summary: Option<String>,
    #[doc = "Unix time in milliseconds."]
    pub occurred_at: i64,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(description = "A timeline event with the evidence available for that event type.")]
pub(crate) struct ActivityDetail {
    pub event: Activity,
    pub evidence: Option<ActivityEvidence>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
#[schema(
    description = "The `kind` identifies the record in `data`. For a write, this is the original proposal."
)]
pub(crate) enum ActivityEvidence {
    Event(Event),
    Change(ObservedChange),
    Write(Box<ProposedWrite>),
    Scan(ScanEvidence),
    Run(RunEvidence),
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Changes between two observations of a library item.")]
pub(crate) struct ObservedChange {
    previous_tracking: Option<bool>,
    tracking: Option<bool>,
    #[doc = "Only fields reported in the newer observation with a new or different value."]
    fields: Vec<ObservedField>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A field's value before and after a change. Each fractional progress value uses the counter recorded with that observation. A missing `before` means Trakkin had no prior observation."
)]
pub(crate) struct ObservedField {
    before: Option<FieldValue>,
    after: FieldValue,
    #[serde(skip_serializing_if = "Option::is_none")]
    before_counter: Option<Box<ProgressCounter>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    after_counter: Option<Box<ProgressCounter>>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScanEvidence {
    pub scan_id: Uuid,
    pub item_count: i32,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A summary of a synchronization run at the time of the activity lookup.")]
pub(crate) struct RunEvidence {
    status: RunStatus,
    trigger: RunTrigger,
    policy_id: Option<Uuid>,

    #[doc = "Up to five of the largest finding groups."]
    findings: Vec<FindingSummary>,
    finding_count: i64,

    #[doc = "Write counts by delivery status."]
    writes: BTreeMap<String, i64>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Events in reverse chronological order.")]
pub(crate) struct ActivityPage {
    pub events: Vec<Activity>,
    #[doc = "Pass as `cursor` to fetch older events. Null at the end of the timeline."]
    pub next_cursor: Option<Uuid>,
}

impl From<activity::Activity> for Activity {
    fn from(source: activity::Activity) -> Self {
        Self {
            id: source.id,
            kind: source.kind,
            status: source.status,
            source_id: source.source_id,
            source_name: source.source_name,
            connection_id: source.connection_id,
            connection_name: source.connection_name,
            connection_icon: source.connection_icon,
            item_key: source.item_key,
            artwork_item_key: source.artwork_item_key,
            artwork: source.artwork.into_iter().map(Into::into).collect(),
            run_id: source.run_id,
            write_id: source.write_id,
            title: source.title,
            summary: source.summary,
            occurred_at: source.occurred_at,
        }
    }
}

impl From<activity::ActivityDetail> for ActivityDetail {
    fn from(source: activity::ActivityDetail) -> Self {
        Self {
            event: source.event.into(),
            evidence: source.evidence.map(Into::into),
        }
    }
}

impl From<activity::ActivityEvidence> for ActivityEvidence {
    fn from(source: activity::ActivityEvidence) -> Self {
        match source {
            activity::ActivityEvidence::Event(value) => Self::Event(value.into()),
            activity::ActivityEvidence::Change(value) => Self::Change(value.into()),
            activity::ActivityEvidence::Write(value) => Self::Write(Box::new((*value).into())),
            activity::ActivityEvidence::Scan(value) => Self::Scan(value.into()),
            activity::ActivityEvidence::Run(value) => Self::Run(value.into()),
        }
    }
}

impl From<activity::ObservedChange> for ObservedChange {
    fn from(source: activity::ObservedChange) -> Self {
        Self {
            previous_tracking: source.previous_tracking,
            tracking: source.tracking,
            fields: source.fields.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<activity::ObservedField> for ObservedField {
    fn from(source: activity::ObservedField) -> Self {
        Self {
            before: source.before.map(Into::into),
            after: source.after.into(),
            before_counter: source.before_counter.map(|value| Box::new((*value).into())),
            after_counter: source.after_counter.map(|value| Box::new((*value).into())),
        }
    }
}

impl From<activity::ScanEvidence> for ScanEvidence {
    fn from(source: activity::ScanEvidence) -> Self {
        Self {
            scan_id: source.scan_id,
            item_count: source.item_count,
        }
    }
}

impl From<activity::RunEvidence> for RunEvidence {
    fn from(source: activity::RunEvidence) -> Self {
        Self {
            status: source.status,
            trigger: source.trigger,
            policy_id: source.policy_id,
            findings: source.findings,
            finding_count: source.finding_count,
            writes: source.writes,
        }
    }
}

impl From<activity::ActivityPage> for ActivityPage {
    fn from(source: activity::ActivityPage) -> Self {
        Self {
            events: source.events.into_iter().map(Into::into).collect(),
            next_cursor: source.next_cursor,
        }
    }
}
