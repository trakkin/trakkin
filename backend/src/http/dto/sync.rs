use serde::Serialize;
use trakkin_provider_sdk::Item;

use crate::{
    http::error::ErrorResponse,
    services::sync::{Change, Plan, Run, Write},
};

#[derive(Serialize)]
pub(in crate::http) struct ItemResponse {
    key: String,
    title: String,
    references: Vec<String>,
    completed: bool,
}

#[derive(Serialize)]
pub(in crate::http) struct PlanResponse {
    changes: Vec<ChangeResponse>,
    unmatched: Vec<ItemResponse>,
}

#[derive(Serialize)]
pub(in crate::http) struct ChangeResponse {
    item: ItemResponse,
    destination: ItemResponse,
}

#[derive(Serialize)]
pub(in crate::http) struct RunResponse {
    writes: Vec<WriteResponse>,
    unmatched: Vec<ItemResponse>,
}

#[derive(Serialize)]
pub(in crate::http) struct WriteResponse {
    #[serde(flatten)]
    change: ChangeResponse,
    error: Option<ErrorResponse>,
}

impl From<Item> for ItemResponse {
    fn from(item: Item) -> Self {
        Self {
            key: item.key,
            title: item.title,
            references: item.references,
            completed: item.completed,
        }
    }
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
            item: change.item.into(),
            destination: change.destination.into(),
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
