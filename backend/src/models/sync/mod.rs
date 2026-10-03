pub(crate) mod policy;
pub(crate) mod routes;

pub use crate::models::catalog::Selection;
pub use policy::{Policy, PolicyDraft, Resolver, Rules, Selected};
pub use routes::{policy_contract, validate_routes};
pub(crate) use routes::{validate_counting, validate_support};

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::catalog::{Field, FieldValue, Item, ProgressCounter};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressCounting {
    #[default]
    Contiguous,
    Highest,
    Cumulative,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewRequest {
    pub sources: Vec<Uuid>,
    pub destinations: Vec<Uuid>,
    #[serde(default)]
    pub progress_counting: ProgressCounting,
    #[serde(default)]
    pub rules: Rules,
    #[serde(default = "policy::selections")]
    pub selections: Vec<Selected>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contributor {
    pub source: Uuid,
    pub item_key: String,
    pub changed_at: Option<i64>,
    pub observation: Option<FieldValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_counter: Option<Box<ProgressCounter>>,
    pub destination_field: Option<Field>,
    pub matched_via: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, utoipa::ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schema(description = "`approve` queues changes. `skip` rejects proposals.")]
pub enum ReviewDecision {
    Approve,
    Skip,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptAction {
    CheckAgain,
    Acknowledge,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(description = "The provider operation.")]
pub enum Operation {
    Update,
    Create,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposedWrite {
    pub mutation: Option<crate::models::catalog::MutationContract>,
    pub interpretation: String,
    pub references: BTreeSet<String>,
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

impl Contributor {
    pub(crate) fn observed(source: Uuid, item: &Item, value: &FieldValue) -> Self {
        Self {
            source,
            item_key: item.key.clone(),
            changed_at: value.changed_at,
            observation: Some(value.clone()),
            progress_counter: item.scaled_counter(&value.field).cloned().map(Box::new),
            destination_field: None,
            matched_via: None,
        }
    }
}

impl ProposedWrite {
    pub(crate) fn needs_review(&self) -> bool {
        self.mutation
            .as_ref()
            .is_some_and(|m| !m.checks_revision || (!m.atomic && self.fields.len() > 1))
    }
}

pub(crate) fn same_values(a: &[FieldValue], b: &[FieldValue]) -> bool {
    a.len() == b.len()
        && a.iter().all(|value| {
            b.iter()
                .any(|other| value.field == other.field && value.value == other.value)
        })
}
