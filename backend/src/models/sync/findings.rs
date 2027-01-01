use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, Serializer};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, ToSchema, sqlx::Type,
)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[schema(
    description = "The reason Trakkin flagged a decision. A finding can explain a fallback even when a write was proposed."
)]
pub enum FindingKind {
    NoDestinationMatch,
    ProgressGap,
    Conflict,
    PrecedenceFallback,
    UnsupportedDirection,
    Safeguard,
    EntryCreationDisabled,
    UnsupportedField,
    DestinationUnavailable,
    LookupFailed,
    MappingDiagnostic,
    IdentifierConflict,
    HistoryUnsupported,
    Locked,
    PlanningFailed,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A count for one reason, optionally limited to a particular library.")]
pub struct FindingSummary {
    pub kind: FindingKind,
    pub library_id: Option<Uuid>,
    pub count: i64,
}

#[derive(Debug, Default)]
pub(crate) struct FindingRecord {
    pub(crate) title: Option<String>,
    pub(crate) item_key: Option<String>,
    pub(crate) reference: Option<String>,
    pub(crate) detail: Option<String>,
}

#[derive(Debug, Default)]
pub struct Findings(BTreeMap<(FindingKind, Option<Uuid>), Vec<FindingRecord>>);

impl Findings {
    pub fn summaries(&self) -> impl Iterator<Item = FindingSummary> {
        self.groups().map(|(summary, _)| summary)
    }

    pub(crate) fn groups(&self) -> impl Iterator<Item = (FindingSummary, &[FindingRecord])> {
        self.0.iter().map(|(&(kind, library_id), records)| {
            (
                FindingSummary {
                    kind,
                    library_id,
                    count: records.len() as i64,
                },
                records.as_slice(),
            )
        })
    }

    pub fn note(&mut self, kind: FindingKind, library_id: Option<Uuid>, detail: impl Into<String>) {
        self.push(
            kind,
            library_id,
            FindingRecord {
                detail: Some(detail.into()),
                ..Default::default()
            },
        );
    }

    pub(crate) fn write(
        &mut self,
        kind: FindingKind,
        write: &super::ProposedWrite,
        detail: String,
    ) {
        self.push(
            kind,
            Some(write.destination),
            FindingRecord {
                title: Some(write.title.clone()),
                item_key: Some(write.item_key.clone()),
                detail: Some(detail),
                ..Default::default()
            },
        );
    }

    pub(crate) fn push(
        &mut self,
        kind: FindingKind,
        library_id: Option<Uuid>,
        record: FindingRecord,
    ) {
        self.0.entry((kind, library_id)).or_default().push(record);
    }

    pub(crate) fn merge(&mut self, other: Self) {
        for (key, mut records) in other.0 {
            self.0.entry(key).or_default().append(&mut records);
        }
    }
}

impl Serialize for Findings {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.summaries())
    }
}
