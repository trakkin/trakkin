use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingStateSnapshot {
    pub fingerprint: String,
    pub evaluation_revision: String,
    pub records: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MappingOperator {
    Equivalence,
    Implication,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueryMappings {
    pub expected_fingerprint: Option<String>,
    pub source: Option<String>,
    pub search: Option<String>,
    pub operator: Option<MappingOperator>,
    pub endpoint: Option<String>,
    pub catalog_only: bool,
    pub limit: u32,
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingResult {
    pub claim_id: String,
    pub canonical_statement: String,
    pub left: String,
    pub operator: String,
    pub right: String,
    pub metadata: Vec<String>,
    pub sources: Vec<String>,
    pub in_catalog: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingPage {
    pub fingerprint: String,
    pub items: Vec<MappingResult>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, sqlx::FromRow)]
pub struct MappingSource {
    pub id: String,
    pub display_name: String,
    pub repository: String,
    pub branch: String,
    pub revision: Option<String>,
    pub mapping_count: i64,
    pub checked_at: Option<time::OffsetDateTime>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AddMappingSource {
    pub display_name: String,
    pub repository: String,
    pub branch: String,
}
