use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "An occurrence in the provider's history. Two occurrences can have the same time."
)]
pub struct Event {
    /// The provider's identifier for this occurrence, when available.
    pub id: Option<String>,
    /// Provider item key in the source library.
    pub item: Option<String>,
    /// Content references associated with the occurrence.
    pub references: Vec<String>,
    pub kind: EventKind,
    pub time: Moment,
    pub progress: Option<Progress>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "What happened at the recorded time. A progress event can include the position reached."
)]
pub enum EventKind {
    Started,
    Progressed,
    Completed,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[schema(
    description = "An exact Unix time in milliseconds or a calendar date in `YYYY-MM-DD` format when no time is known."
)]
pub enum Moment {
    Instant(i64),
    Date(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[schema(description = "A position expressed as a count along an axis, such as 12 episodes.")]
pub struct Progress {
    pub axis: String,
    pub count: u32,
}

#[derive(Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "History for a single item, most recent first.")]
pub struct EventPage {
    pub events: Vec<CatalogEvent>,
    /// Pass as `before` to fetch older events.
    pub next_cursor: Option<Uuid>,
}

#[derive(Serialize, utoipa::ToSchema)]
#[schema(
    description = "A stored history occurrence. Its local UUID is separate from the provider's event ID."
)]
pub struct CatalogEvent {
    pub id: Uuid,
    pub event: Event,
}

impl Moment {
    pub fn sort_timestamp(&self) -> Option<i64> {
        match self {
            Self::Instant(value) => Some(*value),
            Self::Date(value) => {
                let date = time::Date::parse(
                    value,
                    time::macros::format_description!("[year]-[month]-[day]"),
                )
                .ok()?;
                Some(
                    date.midnight()
                        .assume_utc()
                        .unix_timestamp()
                        .saturating_mul(1000),
                )
            }
        }
    }
}
