use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, serde::rfc3339};
use utoipa::ToSchema;
use uuid::Uuid;

use super::catalog::{FieldValue, ProgressCounter};
use crate::{
    models::{
        catalog::Field,
        sync::{self, PolicySettings, Route},
    },
    storage::{
        policies::Policy,
        sync::{self as runs, Run, WriteStatus},
    },
};

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PolicyRequest {
    pub display_name: String,
    pub source: Uuid,
    pub destination: Uuid,
    #[doc = "Minutes between two runs. Leave it out to run by hand only."]
    pub interval_minutes: Option<i32>,
    #[doc = "Whether a run waits until someone has looked at its changes."]
    pub requires_review: bool,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PolicyResponse {
    pub id: Uuid,
    pub display_name: String,
    pub source: LibraryResponse,
    pub destination: LibraryResponse,
    pub interval_minutes: Option<i32>,
    pub requires_review: bool,
    #[serde(with = "rfc3339::option")]
    pub next_run_at: Option<OffsetDateTime>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct LibraryResponse {
    pub id: Uuid,
    #[doc = "Name of the connection and the library."]
    pub name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A source observation used to plan a write.")]
pub(crate) struct Contributor {
    pub source: Uuid,
    pub item_key: String,
    pub observation: Option<FieldValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_counter: Option<Box<ProgressCounter>>,
    #[doc = "The field this observation helped determine."]
    pub destination_field: Option<Field>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The changes planned for one destination item. A proposal is not proof that the provider applied it."
)]
pub(crate) struct ProposedWrite {
    pub interpretation: String,
    #[doc = "ID of the library to update."]
    pub destination: Uuid,
    #[doc = "The provider key in that destination."]
    pub item_key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[doc = "Destination counters with fractional units, captured when this change was planned."]
    pub progress_counters: Vec<ProgressCounter>,
    #[doc = "Requested field values."]
    pub fields: Vec<FieldValue>,
    pub contributors: BTreeSet<Contributor>,
    #[doc = "Observed values that must still match when the write is sent."]
    pub before: Vec<FieldValue>,
    pub operation: sync::Operation,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A run with the first page of writes.")]
pub(crate) struct RunDetail {
    pub run: Run,
    pub writes: Vec<WriteDetail>,
    #[doc = "Pass as `cursor` to the run's writes endpoint."]
    pub next_write_cursor: Option<Uuid>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Delivery status for one proposed write.")]
pub(crate) struct WriteDetail {
    pub id: Uuid,
    #[doc = "How often Trakkin tried to send this write."]
    pub attempts: i32,
    pub document: ProposedWrite,
    pub status: WriteStatus,
    #[doc = "Whether the write changed the destination or it already matched."]
    pub outcome: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "One page of a run's writes. Keep the same run ID when following `nextCursor`."
)]
pub(crate) struct WritesPage {
    pub writes: Vec<WriteDetail>,
    pub next_cursor: Option<Uuid>,
}

impl From<sync::Contributor> for Contributor {
    fn from(source: sync::Contributor) -> Self {
        Self {
            source: source.source,
            item_key: source.item_key,
            observation: source.observation.map(Into::into),
            progress_counter: source
                .progress_counter
                .map(|value| Box::new((*value).into())),
            destination_field: source.destination_field,
        }
    }
}

impl From<sync::ProposedWrite> for ProposedWrite {
    fn from(source: sync::ProposedWrite) -> Self {
        Self {
            interpretation: source.interpretation,
            destination: source.destination,
            item_key: source.item_key,
            title: source.title,
            progress_counters: source
                .progress_counters
                .into_iter()
                .map(Into::into)
                .collect(),
            fields: source.fields.into_iter().map(Into::into).collect(),
            contributors: source.contributors.into_iter().map(Into::into).collect(),
            before: source.before.into_iter().map(Into::into).collect(),
            operation: source.operation,
        }
    }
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

impl From<runs::RunDetail> for RunDetail {
    fn from(source: runs::RunDetail) -> Self {
        Self {
            run: source.run,
            writes: source.writes.into_iter().map(Into::into).collect(),
            next_write_cursor: source.next_write_cursor,
        }
    }
}

impl From<runs::WriteDetail> for WriteDetail {
    fn from(source: runs::WriteDetail) -> Self {
        Self {
            id: source.id,
            attempts: source.attempts,
            document: source.document.into(),
            status: source.status,
            outcome: source.outcome,
            error: source.error,
        }
    }
}

impl From<runs::WritesPage> for WritesPage {
    fn from(source: runs::WritesPage) -> Self {
        Self {
            writes: source.writes.into_iter().map(Into::into).collect(),
            next_cursor: source.next_cursor,
        }
    }
}
