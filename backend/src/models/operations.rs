use serde::Serialize;
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

/// Current library health in one workspace.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Operations {
    /// Identifies the mapping rules and records used for synchronization. Edits to notes alone do not change this revision.
    pub mapping_revision: String,
    pub libraries: Vec<LibraryOperations>,
}

/// Scan and delivery status for one library. All times are Unix milliseconds.
#[derive(Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LibraryOperations {
    pub library_id: Uuid,
    pub name: String,
    /// The provider source still needs verification after a restore.
    pub quarantined: bool,
    /// Trakkin needs a fresh observation of this library after a restore.
    pub restore_pending: bool,
    /// When the last complete item scan finished.
    pub last_complete_at: Option<i64>,
    /// The point through which Trakkin has finished reading history.
    pub history_through: Option<i64>,
    /// Another page of history remains to be read.
    pub history_pending: bool,
    pub history_error: Option<String>,
    pub oldest_queued_at: Option<i64>,
    /// Creation time of the oldest run with an unacknowledged write awaiting confirmation.
    pub oldest_uncertain_at: Option<i64>,
    /// Earliest scheduled retry for a queued write.
    pub next_retry_at: Option<i64>,
    pub rate_limited_until: Option<i64>,
}
