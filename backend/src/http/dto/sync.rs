use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    http::{dto::catalog::ItemResponse, error::ErrorResponse},
    models::catalog::FieldValue,
    services::sync::{Change, Plan, Run, Unmatched, Write},
};

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct PlanResponse {
    changes: Vec<ChangeResponse>,
    unmatched: Vec<UnmatchedResponse>,
}

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct ChangeResponse {
    destination: ItemResponse,
    fields: Vec<FieldValue>,
    #[doc = "Items that the change was decided from."]
    contributors: Vec<ItemResponse>,
}

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct UnmatchedResponse {
    item: ItemResponse,
    #[doc = "Completed items in or below this one that have no match."]
    count: usize,
}

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct RunResponse {
    writes: Vec<WriteResponse>,
    unmatched: Vec<UnmatchedResponse>,
}

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct WriteResponse {
    #[serde(flatten)]
    change: ChangeResponse,
    error: Option<ErrorResponse>,
}

impl From<Plan> for PlanResponse {
    fn from(plan: Plan) -> Self {
        Self {
            changes: plan.changes.into_iter().map(Into::into).collect(),
            unmatched: plan.unmatched.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Change> for ChangeResponse {
    fn from(change: Change) -> Self {
        Self {
            destination: change.destination.into(),
            fields: change.fields,
            contributors: change.contributors.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Unmatched> for UnmatchedResponse {
    fn from(unmatched: Unmatched) -> Self {
        Self {
            item: unmatched.item.into(),
            count: unmatched.count,
        }
    }
}

impl From<Run> for RunResponse {
    fn from(run: Run) -> Self {
        Self {
            writes: run.writes.into_iter().map(Into::into).collect(),
            unmatched: run.unmatched.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Write> for WriteResponse {
    fn from(write: Write) -> Self {
        Self {
            change: write.change.into(),
            error: write.error.as_ref().map(Into::into),
        }
    }
}
