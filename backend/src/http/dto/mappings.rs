use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, serde::rfc3339};
use utoipa::{IntoParams, ToSchema};

use super::scalars::Unsigned64;
use crate::models::mappings::{self, MappingSource, MappingStateSnapshot};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "Equivalence works in both directions. Implication works from the left side of a statement to the right."
)]
pub(crate) enum MappingOperator {
    Equivalence,
    Implication,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The selected record for a mapping claim.")]
pub(crate) struct MappingResult {
    #[doc = "Identifies the assertion independently of its notes."]
    pub claim_id: String,
    #[doc = "Normalized statement without annotations."]
    pub canonical_statement: String,
    #[doc = "Left side of the canonical statement."]
    pub left: String,
    pub operator: String,
    #[doc = "Right side of the canonical statement."]
    pub right: String,
    pub metadata: Vec<String>,
    #[doc = "IDs of sources that contain the claim. `local` stands for `mappings.trk` in the data directory."]
    pub sources: Vec<String>,
    #[doc = "Whether an endpoint is present in your catalog."]
    pub in_catalog: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A page of claims from one mapping snapshot.")]
pub(crate) struct MappingPage {
    pub fingerprint: String,
    pub items: Vec<MappingResult>,
    #[doc = "Pass this opaque value as `cursor` without changing the filters."]
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct MappingQueryParameters {
    #[doc = "Return a conflict if this fingerprint no longer matches the current mappings."]
    pub expected_fingerprint: Option<String>,
    #[doc = "Match claims present in this mapping source, even when another source supplies the selected record."]
    pub source: Option<String>,
    #[doc = "Case-insensitive literal text to find in the canonical record, including its notes."]
    pub search: Option<String>,
    #[doc = "Match a relation and its negative form."]
    pub operator: Option<MappingOperator>,
    #[doc = "Exact media reference on either side of a claim."]
    pub endpoint: Option<String>,
    #[doc = "Only include claims with an endpoint in your catalog."]
    #[serde(default)]
    pub catalog_only: bool,
    #[doc = "Maximum records per page. Defaults to 50. A large record can shorten the page."]
    #[param(minimum = 1, maximum = 1000)]
    pub limit: Option<u32>,
    #[doc = "Use `nextCursor` from the previous page with the same filters."]
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Counts of distinct claims.")]
pub struct MappingStateResponse {
    #[doc = "Identifies the current records and sources."]
    pub fingerprint: String,
    pub records: Unsigned64,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A Git branch that Trakkin follows.")]
pub struct MappingSourceResponse {
    pub id: String,
    pub display_name: String,
    pub repository: String,
    pub branch: String,
    #[doc = "Commit that the mappings come from."]
    pub revision: Option<String>,
    pub mapping_count: i64,
    #[serde(with = "rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub checked_at: Option<OffsetDateTime>,
    #[doc = "Why the last check failed."]
    pub error: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Trakkin follows one branch per source.")]
pub struct AddMappingSourceRequest {
    pub display_name: String,
    #[doc = "HTTPS URL of a Git repository."]
    pub repository: String,
    #[doc = "Short branch name, for example `main`."]
    pub branch: String,
}

impl From<MappingOperator> for mappings::MappingOperator {
    fn from(source: MappingOperator) -> Self {
        match source {
            MappingOperator::Equivalence => Self::Equivalence,
            MappingOperator::Implication => Self::Implication,
        }
    }
}

impl From<mappings::MappingResult> for MappingResult {
    fn from(source: mappings::MappingResult) -> Self {
        Self {
            claim_id: source.claim_id,
            canonical_statement: source.canonical_statement,
            left: source.left,
            operator: source.operator,
            right: source.right,
            metadata: source.metadata,
            sources: source.sources,
            in_catalog: source.in_catalog,
        }
    }
}

impl From<mappings::MappingPage> for MappingPage {
    fn from(source: mappings::MappingPage) -> Self {
        Self {
            fingerprint: source.fingerprint,
            items: source.items.into_iter().map(Into::into).collect(),
            next_cursor: source.next_cursor,
        }
    }
}

impl From<AddMappingSourceRequest> for mappings::AddMappingSource {
    fn from(source: AddMappingSourceRequest) -> Self {
        Self {
            display_name: source.display_name,
            repository: source.repository,
            branch: source.branch,
        }
    }
}

impl From<MappingStateSnapshot> for MappingStateResponse {
    fn from(snapshot: MappingStateSnapshot) -> Self {
        Self {
            fingerprint: snapshot.fingerprint,
            records: Unsigned64(snapshot.records),
        }
    }
}

impl From<MappingSource> for MappingSourceResponse {
    fn from(source: MappingSource) -> Self {
        Self {
            id: source.id,
            display_name: source.display_name,
            repository: source.repository,
            branch: source.branch,
            revision: source.revision,
            mapping_count: source.mapping_count,
            checked_at: source.checked_at,
            error: source.error,
        }
    }
}
