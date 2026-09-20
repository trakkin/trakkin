use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, serde::rfc3339};
use utoipa::ToSchema;

use crate::models::mappings::{AddMappingSource, MappingSource};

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

impl From<AddMappingSourceRequest> for AddMappingSource {
    fn from(source: AddMappingSourceRequest) -> Self {
        Self {
            display_name: source.display_name,
            repository: source.repository,
            branch: source.branch,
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
