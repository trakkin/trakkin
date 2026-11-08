use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: Option<String>,
    pub item: Option<String>,
    pub references: Vec<String>,
    pub kind: EventKind,
    pub time: Moment,
    pub progress: Option<Progress>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Started,
    Progressed,
    Completed,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum Moment {
    Instant(i64),
    Date(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Progress {
    pub axis: String,
    pub count: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventPage {
    pub events: Vec<CatalogEvent>,
    pub next_cursor: Option<Uuid>,
}

#[derive(Serialize)]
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
