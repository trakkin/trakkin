use serde::{Deserialize, Serialize};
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
    #[doc = "Full mapping text, including annotations."]
    pub canonical_record: String,
    #[doc = "Left side of the canonical statement."]
    pub left: String,
    pub operator: String,
    #[doc = "Right side of the canonical statement."]
    pub right: String,
    pub metadata: Vec<String>,
    pub rejected: bool,
    #[doc = "IDs of sources that contain the claim."]
    pub sources: Vec<String>,
    #[doc = "Source that supplied the returned record."]
    pub selected_source: Option<String>,
    #[doc = "Whether an endpoint is present in your workspace's catalog."]
    pub in_catalog: bool,
    #[doc = "One tracked item per matching reference, up to four references. Direct identifiers take precedence over positions in a sequence."]
    pub catalog_items: Vec<MappingCatalogItem>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An example from your workspace, not evidence that a mapping is correct.")]
pub(crate) struct MappingCatalogItem {
    pub reference: String,
    #[doc = "True for a direct item identifier. Otherwise the reference identifies a sequence used by this item."]
    pub direct: bool,
    pub connection_id: uuid::Uuid,
    pub connection_name: String,
    pub source_id: uuid::Uuid,
    pub source_name: String,
    pub item_key: String,
    pub title: String,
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

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "A mapping document to save in the local source.")]
pub(crate) struct SaveMapping {
    #[doc = "Copy `fingerprint` from the last mapping page or state you read."]
    pub expected_fingerprint: String,
    #[doc = "Up to 1,000 distinct mapping records in a single document."]
    pub record: String,
    #[doc = "Claim ID to replace. Supply only one record when replacing a claim."]
    pub replaces: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "`local` holds edits made on this instance. `git` tracks a branch of a remote repository."
)]
pub(crate) enum MappingSourceKind {
    Local,
    Git,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Sets precedence for all mapping sources.")]
pub(crate) struct OrderMappingSources {
    #[doc = "Copy `fingerprint` from the last mapping page or state you read."]
    pub expected_fingerprint: String,
    #[doc = "Every source ID, in order of highest to lowest priority."]
    pub source_ids: Vec<String>,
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
    #[doc = "Match the complete canonical statement without its notes or metadata."]
    pub canonical_statement: Option<String>,
    #[doc = "Look up a claim by its exact ID."]
    pub claim_id: Option<String>,
    #[doc = "Match a relation and its negative form."]
    pub operator: Option<MappingOperator>,
    #[doc = "Exact media reference on either side of a claim."]
    pub endpoint: Option<String>,
    #[doc = "Only include claims with an endpoint in this workspace's catalog."]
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
#[schema(description = "Counts of distinct claims from enabled sources.")]
pub struct MappingStateResponse {
    #[doc = "Identifies the current records and source settings. Use it to guard the next edit."]
    pub fingerprint: String,
    pub records: Unsigned64,
    #[doc = "Claims that are not rejected. An active claim may still conflict with another claim."]
    pub active: Unsigned64,
    pub rejected: Unsigned64,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A local collection or a Git branch checked on a schedule.")]
pub struct MappingSourceResponse {
    pub id: String,
    #[doc = "Lower numbers take precedence, starting at zero."]
    pub priority: u32,
    pub display_name: String,
    pub kind: MappingSourceKind,
    pub url: Option<String>,
    pub branch: Option<String>,
    pub interval_minutes: Option<i32>,
    pub enabled: bool,
    #[doc = "Records kept locally, including those from a disabled source."]
    pub cached_records: Unsigned64,
    #[doc = "Last imported Git commit or local edit ID."]
    pub revision: Option<String>,
    #[schema(format = DateTime)]
    pub last_checked_at: Option<String>,
    #[schema(format = DateTime)]
    pub check_started_at: Option<String>,
    #[doc = "Last successful check, including checks with no new commit."]
    #[schema(format = DateTime)]
    pub last_successful_check_at: Option<String>,
    #[doc = "When the stored records were last updated."]
    #[schema(format = DateTime)]
    pub last_updated_at: Option<String>,
    #[schema(format = DateTime)]
    pub next_check_at: Option<String>,
    pub consecutive_failures: u32,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Mapping sources in priority order, including disabled sources.")]
pub struct MappingSourcesResponse {
    pub fingerprint: String,
    pub sources: Vec<MappingSourceResponse>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Settings for a Git repository. Trakkin follows one branch per source.")]
pub struct SaveMappingSourceRequest {
    #[doc = "Copy `fingerprint` from the last mapping page or state you read."]
    pub expected_fingerprint: String,
    pub display_name: String,
    pub url: String,
    #[doc = "Short branch name, for example `main`."]
    pub branch: String,
    #[schema(minimum = 1, maximum = 10080)]
    pub interval_minutes: i32,
    pub enabled: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Controls whether the source participates in mapping resolution.")]
pub struct SetMappingSourceEnabledRequest {
    #[doc = "Copy `fingerprint` from the last mapping page or state you read."]
    pub expected_fingerprint: String,
    pub enabled: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Applies or removes a local exclusion for a claim.")]
pub struct DecideMappingRequest {
    #[doc = "Copy `fingerprint` from the last mapping page or state you read."]
    pub expected_fingerprint: String,
    #[doc = "Set to true to exclude this claim, or false to remove an exclusion."]
    pub rejected: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Protects an edit against intervening changes to mapping data or source settings."
)]
pub struct ExpectedFingerprintRequest {
    #[doc = "Copy `fingerprint` from the last mapping page or state you read."]
    pub expected_fingerprint: String,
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
            canonical_record: source.canonical_record,
            left: source.left,
            operator: source.operator,
            right: source.right,
            metadata: source.metadata,
            rejected: source.rejected,
            sources: source.sources,
            selected_source: source.selected_source,
            in_catalog: source.in_catalog,
            catalog_items: source.catalog_items.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<mappings::MappingCatalogItem> for MappingCatalogItem {
    fn from(source: mappings::MappingCatalogItem) -> Self {
        Self {
            reference: source.reference,
            direct: source.direct,
            connection_id: source.connection_id,
            connection_name: source.connection_name,
            source_id: source.source_id,
            source_name: source.source_name,
            item_key: source.item_key,
            title: source.title,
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

impl From<SaveMapping> for mappings::SaveMapping {
    fn from(source: SaveMapping) -> Self {
        Self {
            expected_fingerprint: source.expected_fingerprint,
            record: source.record,
            replaces: source.replaces,
        }
    }
}

impl From<mappings::MappingSourceKind> for MappingSourceKind {
    fn from(source: mappings::MappingSourceKind) -> Self {
        match source {
            mappings::MappingSourceKind::Local => Self::Local,
            mappings::MappingSourceKind::Git => Self::Git,
        }
    }
}

impl From<OrderMappingSources> for mappings::OrderMappingSources {
    fn from(source: OrderMappingSources) -> Self {
        Self {
            expected_fingerprint: source.expected_fingerprint,
            source_ids: source.source_ids,
        }
    }
}

impl From<MappingStateSnapshot> for MappingStateResponse {
    fn from(snapshot: MappingStateSnapshot) -> Self {
        Self {
            fingerprint: snapshot.fingerprint,
            records: Unsigned64(snapshot.records),
            active: Unsigned64(snapshot.active),
            rejected: Unsigned64(snapshot.rejected),
        }
    }
}

impl TryFrom<MappingSource> for MappingSourceResponse {
    type Error = time::error::Format;

    fn try_from(status: MappingSource) -> Result<Self, Self::Error> {
        let timestamp = |value: time::OffsetDateTime| {
            value.format(&time::format_description::well_known::Rfc3339)
        };
        Ok(Self {
            id: status.id,
            priority: status.priority,
            display_name: status.display_name,
            kind: status.kind.into(),
            url: status.url,
            branch: status.branch,
            interval_minutes: status.interval_minutes,
            enabled: status.enabled,
            cached_records: Unsigned64(status.cached_records),
            revision: status.revision,
            last_checked_at: status.last_checked_at.map(timestamp).transpose()?,
            check_started_at: status.check_started_at.map(timestamp).transpose()?,
            last_successful_check_at: status.last_successful_check_at.map(timestamp).transpose()?,
            last_updated_at: status.last_updated_at.map(timestamp).transpose()?,
            next_check_at: status.next_check_at.map(timestamp).transpose()?,
            consecutive_failures: status.consecutive_failures,
            last_error: status.last_error,
        })
    }
}
