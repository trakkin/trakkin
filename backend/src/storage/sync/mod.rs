mod delivery;
mod evidence;
mod findings;
mod locks;
mod planning;
mod policies;
mod recovery;
mod removals;
mod review;
mod runs;
mod work;

pub use crate::models::sync::{Lock, LockMode};
pub use delivery::{ClaimedWrite, Delivery, HistoryReservation};
pub use findings::{Finding, FindingItem, FindingItemsPage, FindingsPage};
pub use planning::RunTrigger;
pub(crate) use recovery::UndoWrite;
pub use runs::{RunsPage, WritesPage};

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

use super::catalog;
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::{schedule::ScheduleError, sync::ProposedWrite},
};
use evidence::{evidence_current, supersede};
use review::release_event;

#[derive(Clone)]
pub struct SyncStore(PgPool);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    #[error(transparent)]
    Random(#[from] getrandom::Error),
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Schedule(#[from] ScheduleError),
    #[error("this policy already has an active run")]
    ActiveRun,
    #[error("the policy or run changed")]
    Changed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[schema(
    description = "`previewed` and `awaiting_review` indicate a saved plan. While `applying`, individual writes may still need review."
)]
pub enum RunStatus {
    Queued,
    Planning,
    Previewed,
    AwaitingReview,
    Applying,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[schema(
    description = "An `uncertain` write may already have taken effect. `reading_back` checks the destination without resending the operation."
)]
pub enum WriteStatus {
    Review,
    Queued,
    Dispatching,
    ReadingBack,
    Applied,
    Failed,
    Uncertain,
    Skipped,
    Blocked,
    Cancelled,
}

#[derive(Debug, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "One execution of a policy, catalog edit or recovery.")]
pub struct Run {
    pub id: Uuid,
    #[doc = "Absent for catalog edits, recovery and removed policies."]
    pub policy_id: Option<Uuid>,
    pub trigger: RunTrigger,
    pub review_token: Uuid,
    pub name: String,
    pub status: RunStatus,
    pub finding_count: i64,
    #[doc = "Number of proposals across all pages, regardless of delivery status."]
    pub write_count: i64,
    #[doc = "Unix time in milliseconds."]
    pub created_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDetail {
    pub impact: ReviewImpact,
    pub coverage: Option<crate::models::sync::PlanCoverage>,
    pub mapping_revision: Option<String>,
    pub request: Option<crate::models::sync::PreviewRequest>,
    pub run: Run,
    pub groups: Vec<WriteGroup>,
    pub writes: Vec<WriteDetail>,
    pub next_write_cursor: Option<Uuid>,
}

#[derive(Debug, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Counts for all writes still awaiting review, including later pages. One write can affect more than one count."
)]
pub struct ReviewImpact {
    pub pending: i64,
    #[doc = "Writes that would add a new library entry."]
    pub entries: i64,
    pub entry_removals: i64,
    #[doc = "Writes that explicitly append history."]
    pub history: i64,
    #[doc = "Writes that could add history as a side effect."]
    pub indirect_history: i64,
    #[doc = "Writes that would clear at least one field."]
    pub clearances: i64,
    pub rating_changes: i64,
    pub status_changes: i64,
    pub completion_changes: i64,
    pub list_removals: i64,
    pub note_changes: i64,
}

#[derive(Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct WriteGroup {
    pub destination: Uuid,
    pub parent: String,
    pub title: String,
    pub artwork_item_key: String,
    #[sqlx(json)]
    pub artwork: crate::models::catalog::Artwork,
    pub count: i64,
    pub pending: i64,
    pub attention: i64,
    pub entries: i64,
}

#[derive(Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct WriteDetail {
    pub artwork_source_id: Uuid,
    pub artwork_item_key: String,
    #[sqlx(json)]
    pub artwork: crate::models::catalog::Artwork,
    pub id: Uuid,
    #[sqlx(json)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effect_receipts: Vec<EffectReceipt>,
    pub attempts: i32,
    pub resolution: Option<String>,
    pub outcome: Option<String>,
    #[sqlx(json)]
    pub document: ProposedWrite,
    pub status: WriteStatus,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectReceipt {
    pub channel: crate::models::catalog::Selection,
    pub field: Option<crate::models::catalog::Field>,
    pub event: Option<String>,
    pub confirmed: bool,
}

impl From<catalog::Error> for Error {
    fn from(error: catalog::Error) -> Self {
        match error {
            catalog::Error::Database(e) => Self::Database(e),
            catalog::Error::Invalid(message) => Self::Invalid(message),
            catalog::Error::Unavailable | catalog::Error::Changed => Self::Changed,
        }
    }
}

impl From<Error> for ApplicationError {
    fn from(error: Error) -> Self {
        match error {
            Error::Random(error) => error.into(),
            Error::Invalid(message) => Self::new(ApplicationErrorCode::InvalidRequest, message),
            Error::Schedule(error) => Self::field(
                ApplicationErrorCode::InvalidField,
                "Check the schedule",
                "schedule.expression",
                "invalid_cron",
                error.to_string(),
            ),
            Error::Changed | Error::ActiveRun => Self::new(
                ApplicationErrorCode::SynchronizationChanged,
                error.to_string(),
            ),
            Error::Database(error) => {
                tracing::error!(%error, "sync storage failed");
                Self::internal("sync storage failed")
            }
        }
    }
}

impl SyncStore {
    pub fn new(pool: PgPool) -> Self {
        Self(pool)
    }
}
