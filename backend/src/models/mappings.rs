use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use trakkin_mappings_language::{Location, Severity, StatementForm};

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
    pub user_id: uuid::Uuid,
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
    pub form: StatementForm,
    pub metadata: Vec<String>,
    pub rejected: bool,
    pub sources: Vec<String>,
    pub selected_source: String,
    pub catalog_items: Vec<MappingCatalogItem>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingCatalogItem {
    pub reference: String,
    pub direct: bool,
    pub connection_id: uuid::Uuid,
    pub connection_name: String,
    pub source_id: uuid::Uuid,
    pub source_name: String,
    pub item_key: String,
    pub title: String,
    pub artwork: super::catalog::Artwork,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingPage {
    pub fingerprint: String,
    pub records: u64,
    pub rejected: u64,
    pub items: Vec<MappingResult>,
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CheckMapping {
    pub user_id: uuid::Uuid,
    pub text: String,
    pub form: Option<StatementForm>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingCheck {
    pub record: Option<String>,
    pub form: Option<StatementForm>,
    pub entries: BTreeMap<String, MappingEntry>,
    pub diagnostics: Vec<MappingDiagnostic>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingDiagnostic {
    pub severity: Severity,
    pub message: String,
    pub location: Option<Location>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchMappingEntries {
    pub user_id: uuid::Uuid,
    pub query: String,
    pub source_id: Option<uuid::Uuid>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingEntry {
    pub reference: String,
    pub title: String,
    pub source_id: uuid::Uuid,
    pub item_key: String,
    pub libraries: Vec<MappingLibrary>,
    pub artwork: super::catalog::Artwork,
    pub parts: Vec<MappingPart>,
    pub identifiers: Vec<MappingIdentifier>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingLibrary {
    pub source_name: String,
    pub connection_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingIdentifier {
    pub reference: String,
    pub parts: Vec<MappingPart>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingPart {
    pub target: String,
    pub fields: Vec<MappingField>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingField {
    pub name: String,
    pub role: MappingFieldRole,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum MappingFieldRole {
    Segment,
    Ordinal,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListMappingPositions {
    pub user_id: uuid::Uuid,
    pub reference: String,
    pub target: String,
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingPositions {
    pub rows: Vec<MappingPosition>,
    pub next: Option<String>,
    pub complete: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingPosition {
    pub coordinates: BTreeMap<String, String>,
    pub context: BTreeMap<String, String>,
    pub label: String,
    pub detail: String,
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
    /// `None` checks only on request.
    pub interval_minutes: Option<i32>,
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolveMappingUnits {
    pub expected_fingerprint: Option<String>,
    pub unit_keys: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Mapping claims that relate to one of the item's addresses.")]
pub struct ItemMapping {
    pub unit_key: String,
    #[doc = "Use each ID as `claimId` in a mapping query to get the record."]
    pub claim_ids: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedMappings {
    pub fingerprint: String,
    pub units: Vec<ItemMapping>,
    pub diagnostics: Vec<String>,
}
