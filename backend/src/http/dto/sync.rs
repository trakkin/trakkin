use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, serde::rfc3339};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::dto::catalog::ItemResponse,
    models::{catalog::FieldValue, sync::Contributor},
    storage::sync::{Run, RunStatus, Write, WriteStatus},
};

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct RunResponse {
    id: Uuid,
    source: RunLibraryResponse,
    destination: RunLibraryResponse,
    status: RunStatus,
    changes: i64,
    applied: i64,
    failed: i64,
    #[serde(with = "rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "rfc3339::option")]
    finished_at: Option<OffsetDateTime>,
    error: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct RunLibraryResponse {
    id: Uuid,
    #[doc = "Name of the connection and the library."]
    name: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct WriteResponse {
    id: Uuid,
    destination: ItemResponse,
    #[doc = "Titles that contain the item, outermost first."]
    ancestors: Vec<String>,
    fields: Vec<FieldValue>,
    #[doc = "Items that the change was decided from."]
    contributors: Vec<Contributor>,
    status: WriteStatus,
    attempts: i32,
    #[serde(with = "rfc3339")]
    next_attempt_at: OffsetDateTime,
    error: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(in crate::http) struct ReviewRequest {
    #[doc = "Whether the run writes this change."]
    pub(in crate::http) include: bool,
}

impl From<Run> for RunResponse {
    fn from(run: Run) -> Self {
        Self {
            id: run.id,
            source: RunLibraryResponse {
                id: run.route.source,
                name: run.source_name,
            },
            destination: RunLibraryResponse {
                id: run.route.destination,
                name: run.destination_name,
            },
            status: run.status,
            changes: run.changes,
            applied: run.applied,
            failed: run.failed,
            created_at: run.created_at,
            finished_at: run.finished_at,
            error: run.error,
        }
    }
}

impl From<Write> for WriteResponse {
    fn from(write: Write) -> Self {
        Self {
            id: write.id,
            destination: write.change.destination.into(),
            ancestors: write.change.ancestors,
            fields: write.change.fields,
            contributors: write.change.contributors,
            status: write.status,
            attempts: write.attempts,
            next_attempt_at: write.next_attempt_at,
            error: write.error,
        }
    }
}
