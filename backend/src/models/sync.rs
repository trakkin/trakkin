use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use super::catalog::{Field, FieldValue, Item, ProgressCounter};

#[derive(Clone, Copy, Debug, FromRow)]
pub struct Route {
    #[sqlx(rename = "source_id")]
    pub source: Uuid,
    #[sqlx(rename = "destination_id")]
    pub destination: Uuid,
}

#[derive(Debug)]
pub struct PolicySettings {
    pub display_name: String,
    pub route: Route,
    pub interval_minutes: Option<i32>,
    pub requires_review: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contributor {
    pub source: Uuid,
    pub item_key: String,
    pub observation: Option<FieldValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_counter: Option<Box<ProgressCounter>>,
    pub destination_field: Option<Field>,
}

#[derive(Clone, Copy, Debug, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schema(description = "`approve` queues changes. `skip` rejects proposals.")]
pub enum ReviewDecision {
    Approve,
    Skip,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(description = "The provider operation.")]
pub enum Operation {
    Update,
    Create,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposedWrite {
    pub interpretation: String,
    pub destination: Uuid,
    pub item_key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub progress_counters: Vec<ProgressCounter>,
    pub fields: Vec<FieldValue>,
    pub contributors: BTreeSet<Contributor>,
    pub before: Vec<FieldValue>,
    pub operation: Operation,
}

#[derive(Clone, Debug, Deserialize, Eq, FromRow, PartialEq, Serialize, ToSchema)]
pub struct Unmatched {
    #[sqlx(rename = "item_key")]
    pub key: String,
    pub title: String,
    #[doc = "Watched items in or below this one that have no match."]
    pub count: i64,
}

impl Contributor {
    pub(crate) fn observed(source: Uuid, item: &Item, value: &FieldValue) -> Self {
        Self {
            source,
            item_key: item.key.clone(),
            observation: Some(value.clone()),
            progress_counter: item.scaled_counter(&value.field).cloned().map(Box::new),
            destination_field: None,
        }
    }
}

pub(crate) fn same_values(a: &[FieldValue], b: &[FieldValue]) -> bool {
    a.len() == b.len()
        && a.iter().all(|value| {
            b.iter()
                .any(|other| value.field == other.field && value.value == other.value)
        })
}
