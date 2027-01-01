use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use trakkin_mappings_language::{Location, Severity, StatementForm};

pub const LOCAL_SOURCE: &str = "local";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingState {
    pub fingerprint: String,
    pub evaluation_revision: String,
    pub records: u64,
    pub active: u64,
    pub rejected: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "Equivalence works in both directions. Implication works from the left side of a statement to the right."
)]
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
    pub mapping_id: Option<String>,
    pub operator: Option<MappingOperator>,
    pub endpoint: Option<String>,
    pub catalog_only: bool,
    pub limit: u32,
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingResult {
    pub mapping_id: String,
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
    pub library_id: uuid::Uuid,
    pub library_name: String,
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

#[derive(Clone, Debug, Eq, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A problem found while checking a mapping.")]
pub struct MappingDiagnostic {
    pub severity: Severity,
    pub message: String,
    /// The selection the problem belongs to, when it belongs to one.
    #[schema(required = true)]
    pub location: Option<Location>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchMappingEntries {
    pub user_id: uuid::Uuid,
    pub query: String,
    pub library_id: Option<uuid::Uuid>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingEntry {
    pub reference: String,
    pub title: String,
    pub library_id: uuid::Uuid,
    pub item_key: String,
    pub libraries: Vec<MappingLibrary>,
    pub artwork: super::catalog::Artwork,
    pub parts: Vec<MappingPart>,
    pub identifiers: Vec<MappingIdentifier>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MappingLibrary {
    pub library_name: String,
    pub connection_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An identifier a mapping can use for a catalog item.")]
pub struct MappingIdentifier {
    pub reference: String,
    pub parts: Vec<MappingPart>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A part of an entry and the fields that select positions within it.")]
pub struct MappingPart {
    pub target: String,
    pub fields: Vec<MappingField>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A field that selects positions within an entry part.")]
pub struct MappingField {
    pub name: String,
    pub role: MappingFieldRole,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "Segment fields group positions. The ordinal field counts positions within a segment."
)]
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

#[derive(Clone, Debug, Eq, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A page of positions within an entry part, from your catalog.")]
pub struct MappingPositionPage {
    pub rows: Vec<MappingPosition>,
    /// Pass this value as `cursor` to read the next page.
    #[schema(required = true)]
    pub next_cursor: Option<String>,
    /// Whether your catalog holds every position that the entry counts.
    pub complete: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A position within an entry part that your catalog holds.")]
pub struct MappingPosition {
    /// The ordinal field and its value.
    pub coordinates: BTreeMap<String, String>,
    /// Segment fields and their values.
    pub context: BTreeMap<String, String>,
    pub label: String,
    /// Title of a catalog item at this position.
    pub detail: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "A mapping document to save in the local source.")]
pub struct SaveMappingRequest {
    /// Copy `fingerprint` from the last mapping page or state you read.
    pub expected_fingerprint: String,
    /// Up to 1,000 distinct mapping records in a single document.
    pub record: String,
    /// Mapping ID to replace. Supply only one record when replacing a claim.
    pub replaces: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecideMapping {
    pub expected_fingerprint: String,
    pub mapping_id: String,
    pub rejected: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TargetMapping {
    pub expected_fingerprint: String,
    pub mapping_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, sqlx::Type, utoipa::ToSchema)]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "`local` holds edits made on this instance. `git` tracks a branch of a remote repository."
)]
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
pub struct MappingSources {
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

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Sets precedence for all mapping sources.")]
pub struct OrderMappingSourcesRequest {
    /// Copy `fingerprint` from the last mapping page or state you read.
    pub expected_fingerprint: String,
    /// Every source ID, in order of highest to lowest priority.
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
    /// Use each ID as `mappingId` in a mapping query to get the record.
    pub mapping_ids: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedMappings {
    pub fingerprint: String,
    pub units: Vec<ItemMapping>,
    pub diagnostics: Vec<String>,
}
