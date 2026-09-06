use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, serde::rfc3339};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::storage::mappings::MappingSource;

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::http) struct AddMappingSourceRequest {
    pub(in crate::http) display_name: String,
    #[doc = "HTTPS URL of a Git repository, or its folder on the server."]
    pub(in crate::http) repository: String,
    pub(in crate::http) branch: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct MappingSourceResponse {
    id: Uuid,
    display_name: String,
    repository: String,
    branch: String,
    #[doc = "Commit that the mappings come from."]
    revision: Option<String>,
    mapping_count: i64,
    #[serde(with = "rfc3339::option")]
    checked_at: Option<OffsetDateTime>,
    #[doc = "Why the last check failed."]
    error: Option<String>,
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
