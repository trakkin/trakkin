use serde::{Deserialize, Serialize};

pub const LOCAL_SOURCE: &str = "local";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingStateSnapshot {
    pub fingerprint: String,
    pub evaluation_revision: String,
    pub records: u64,
    pub active: u64,
    pub rejected: u64,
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
    pub canonical_statement: Option<String>,
    pub claim_id: Option<String>,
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
    pub canonical_record: String,
    pub left: String,
    pub operator: String,
    pub right: String,
    pub metadata: Vec<String>,
    pub rejected: bool,
    pub sources: Vec<String>,
    pub selected_source: Option<String>,
    pub in_catalog: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingPage {
    pub fingerprint: String,
    pub items: Vec<MappingResult>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveMapping {
    pub expected_fingerprint: String,
    pub record: String,
    pub replaces: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecideMapping {
    pub expected_fingerprint: String,
    pub claim_id: String,
    pub rejected: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetMapping {
    pub expected_fingerprint: String,
    pub claim_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum MappingSourceKind {
    Local,
    Git,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingSource {
    pub id: String,
    pub priority: u32,
    pub display_name: String,
    pub kind: MappingSourceKind,
    pub enabled: bool,
    pub url: Option<String>,
    pub branch: Option<String>,
    pub interval_minutes: Option<i32>,
    pub cached_records: u64,
    pub revision: Option<String>,
    pub last_checked_at: Option<time::OffsetDateTime>,
    pub check_started_at: Option<time::OffsetDateTime>,
    pub last_successful_check_at: Option<time::OffsetDateTime>,
    pub last_updated_at: Option<time::OffsetDateTime>,
    pub next_check_at: Option<time::OffsetDateTime>,
    pub consecutive_failures: u32,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingSourcesSnapshot {
    pub fingerprint: String,
    pub sources: Vec<MappingSource>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaveMappingSource {
    pub expected_fingerprint: String,
    pub id: Option<String>,
    pub display_name: String,
    pub url: String,
    pub branch: String,
    pub interval_minutes: i32,
    pub enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetMappingSource {
    pub expected_fingerprint: String,
    pub id: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SetMappingSourceEnabled {
    pub expected_fingerprint: String,
    pub id: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrderMappingSources {
    pub expected_fingerprint: String,
    pub source_ids: Vec<String>,
}
