use serde::Serialize;
use trakkin_web::PublicUrl;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    images::{Artwork, provider_icon},
    sync::ProposedWrite,
};
use crate::{
    models::catalog::Event,
    storage::activity::{self, ObservedChange, RunEvidence, ScanEvidence},
};

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A single entry in the workspace timeline.")]
pub(crate) struct Activity {
    pub id: Uuid,
    pub kind: String,
    pub status: String,
    pub library_id: Option<Uuid>,
    pub library_name: Option<String>,
    pub connection_id: Option<Uuid>,
    pub connection_name: Option<String>,
    /// Path to the icon of the connection's provider.
    #[schema(required = true)]
    pub provider_icon: Option<String>,
    pub item_key: Option<String>,
    /// Pictures of the nearest item with a portrait: the affected item, its parent or its grandparent. Otherwise the affected item's own pictures.
    pub artwork: Artwork,
    pub run_id: Option<Uuid>,
    /// The individual write behind this event, when applicable.
    pub write_id: Option<Uuid>,
    pub title: String,
    pub summary: Option<String>,
    /// Unix time in milliseconds.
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

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Events in reverse chronological order.")]
pub(crate) struct ActivityPage {
    pub events: Vec<Activity>,
    /// Pass as `cursor` to fetch older events. Null at the end of the timeline.
    pub next_cursor: Option<Uuid>,
}

impl Activity {
    fn from_activity(source: activity::Activity, public_url: &PublicUrl) -> Self {
        Self {
            provider_icon: source
                .provider_id
                .filter(|_| source.provider_icon)
                .map(|provider_id| provider_icon(&provider_id, public_url)),
            artwork: source.library_id.zip(source.artwork_item_key).map_or_else(
                Artwork::default,
                |(library_id, item_key)| {
                    Artwork::from_item(&source.artwork, library_id, &item_key, public_url)
                },
            ),
            id: source.id,
            kind: source.kind,
            status: source.status,
            library_id: source.library_id,
            library_name: source.library_name,
            connection_id: source.connection_id,
            connection_name: source.connection_name,
            item_key: source.item_key,
            run_id: source.run_id,
            write_id: source.write_id,
            title: source.title,
            summary: source.summary,
            occurred_at: source.occurred_at,
        }
    }
}

impl ActivityDetail {
    pub(in crate::http) fn from_detail(
        source: activity::ActivityDetail,
        public_url: &PublicUrl,
    ) -> Self {
        Self {
            event: Activity::from_activity(source.event, public_url),
            evidence: source.evidence.map(Into::into),
        }
    }
}

impl From<activity::ActivityEvidence> for ActivityEvidence {
    fn from(source: activity::ActivityEvidence) -> Self {
        match source {
            activity::ActivityEvidence::Event(value) => Self::Event(value),
            activity::ActivityEvidence::Change(value) => Self::Change(value),
            activity::ActivityEvidence::Write(value) => Self::Write(Box::new((*value).into())),
            activity::ActivityEvidence::Scan(value) => Self::Scan(value),
            activity::ActivityEvidence::Run(value) => Self::Run(value),
        }
    }
}

impl ActivityPage {
    pub(in crate::http) fn from_page(
        source: activity::ActivityPage,
        public_url: &PublicUrl,
    ) -> Self {
        Self {
            events: source
                .events
                .into_iter()
                .map(|event| Activity::from_activity(event, public_url))
                .collect(),
            next_cursor: source.next_cursor,
        }
    }
}
