use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, serde::rfc3339};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    http::dto::catalog::ItemResponse,
    models::{
        catalog::FieldValue,
        sync::{Contributor, PolicySettings, Route},
    },
    storage::{
        policies::Policy,
        sync::{Run, RunStatus, Write, WriteStatus},
    },
};

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::http) struct PolicyRequest {
    display_name: String,
    source: Uuid,
    destination: Uuid,
    #[doc = "Minutes between two runs. Leave it out to run by hand only."]
    interval_minutes: Option<i32>,
    #[doc = "Whether a run waits until someone has looked at its changes."]
    requires_review: bool,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct PolicyResponse {
    id: Uuid,
    display_name: String,
    source: LibraryResponse,
    destination: LibraryResponse,
    interval_minutes: Option<i32>,
    requires_review: bool,
    #[serde(with = "rfc3339::option")]
    next_run_at: Option<OffsetDateTime>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct RunResponse {
    id: Uuid,
    policy_id: Uuid,
    policy_name: String,
    source: LibraryResponse,
    destination: LibraryResponse,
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
pub(in crate::http) struct LibraryResponse {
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

impl From<PolicyRequest> for PolicySettings {
    fn from(request: PolicyRequest) -> Self {
        Self {
            display_name: request.display_name,
            route: Route {
                source: request.source,
                destination: request.destination,
            },
            interval_minutes: request.interval_minutes,
            requires_review: request.requires_review,
        }
    }
}

impl From<Policy> for PolicyResponse {
    fn from(policy: Policy) -> Self {
        Self {
            id: policy.id,
            display_name: policy.display_name,
            source: LibraryResponse {
                id: policy.route.source,
                name: policy.source_name,
            },
            destination: LibraryResponse {
                id: policy.route.destination,
                name: policy.destination_name,
            },
            interval_minutes: policy.interval_minutes,
            requires_review: policy.requires_review,
            next_run_at: policy.next_run_at,
        }
    }
}

impl From<Run> for RunResponse {
    fn from(run: Run) -> Self {
        Self {
            id: run.id,
            policy_id: run.policy_id,
            policy_name: run.policy_name,
            source: LibraryResponse {
                id: run.route.source,
                name: run.source_name,
            },
            destination: LibraryResponse {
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
