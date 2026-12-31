use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use trakkin_mappings_language::{Location, Severity, StatementForm};
use trakkin_web::PublicUrl;
use utoipa::{IntoParams, ToSchema};

use super::{images::Artwork, scalars::Unsigned64};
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
    #[doc = "The canonical statement as a form."]
    pub form: StatementForm,
    pub metadata: Vec<String>,
    pub rejected: bool,
    #[doc = "IDs of sources that contain the claim."]
    pub sources: Vec<String>,
    #[doc = "Source that supplied the returned record."]
    pub selected_source: String,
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
    pub artwork: Artwork,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A page of claims from one mapping snapshot.")]
pub(crate) struct MappingPage {
    pub fingerprint: String,
    #[doc = "Claims matching all filters across every page."]
    pub records: Unsigned64,
    pub active: Unsigned64,
    pub rejected: Unsigned64,
    pub items: Vec<MappingResult>,
    #[doc = "Pass this opaque value as `cursor` without changing the filters."]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Mapping text to check without saving it.",
    examples(json!({"text": "catalog.example://film/42 <=> archive.example://movie/7", "form": null}))
)]
pub struct CheckMappingRequest {
    #[doc = "Up to 1,000 mapping records. With `form`, the text supplies the notes for a single record."]
    pub text: String,
    #[doc = "Replaces the statement of the record in `text`."]
    pub form: Option<StatementForm>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The result of checking a mapping without saving it.")]
pub(crate) struct MappingCheck {
    #[doc = "Canonical mapping text. Null when the text cannot be read as mappings."]
    #[schema(required = true)]
    pub record: Option<String>,
    #[doc = "The statement as a form. Null unless the text holds exactly one readable record."]
    #[schema(required = true)]
    pub form: Option<StatementForm>,
    #[doc = "Catalog entries for the references in `form`, keyed by reference."]
    pub entries: BTreeMap<String, MappingEntry>,
    pub diagnostics: Vec<MappingDiagnostic>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A problem found while checking a mapping.")]
pub(crate) struct MappingDiagnostic {
    pub severity: Severity,
    pub message: String,
    #[doc = "The selection the problem belongs to, when it belongs to one."]
    #[schema(required = true)]
    pub location: Option<Location>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A tracked item from your catalog that a mapping can reference.")]
pub(crate) struct MappingEntry {
    pub reference: String,
    pub title: String,
    #[doc = "The libraries and connections that hold the item."]
    pub detail: String,
    pub artwork: Artwork,
    #[schema(required = true)]
    pub link: Option<String>,
    #[doc = "Parts of the entry that a selection can narrow to, as seen in your catalog."]
    pub parts: Vec<MappingPart>,
    #[doc = "Every identifier of the catalog item, its own first and then its alternates in matching order. Empty when the entry describes a single reference."]
    pub identifiers: Vec<MappingIdentifier>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An identifier a mapping can use for a catalog item.")]
pub(crate) struct MappingIdentifier {
    pub reference: String,
    pub parts: Vec<MappingPart>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A part of an entry and the fields that select positions within it.")]
pub(crate) struct MappingPart {
    pub target: String,
    pub fields: Vec<MappingField>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A field that selects positions within an entry part.")]
pub(crate) struct MappingField {
    pub name: String,
    pub role: MappingFieldRole,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "Segment fields group positions. The ordinal field counts positions within a segment."
)]
pub(crate) enum MappingFieldRole {
    Segment,
    Ordinal,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A page of positions within an entry part, from your catalog.")]
pub(crate) struct MappingPositions {
    pub rows: Vec<MappingPosition>,
    #[doc = "Pass this value as `cursor` to read the next page."]
    #[schema(required = true)]
    pub next: Option<String>,
    #[doc = "Whether your catalog holds every position that the entry counts."]
    pub complete: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A position within an entry part that your catalog holds.")]
pub(crate) struct MappingPosition {
    #[doc = "The ordinal field and its value."]
    pub coordinates: BTreeMap<String, String>,
    #[doc = "Segment fields and their values."]
    pub context: BTreeMap<String, String>,
    pub label: String,
    #[doc = "Title of a catalog item at this position."]
    pub detail: String,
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

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct MappingEntriesParameters {
    #[doc = "Case-insensitive text to find in item titles, or an exact reference."]
    pub search: String,
    #[doc = "Only include items from this library."]
    pub source_id: Option<uuid::Uuid>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct MappingPositionsParameters {
    #[doc = "Reference of the entry."]
    pub reference: String,
    #[doc = "Target of one of the entry's `parts`."]
    pub target: String,
    #[doc = "Use `next` from the previous page."]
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
    #[doc = "`null` for a source that is only checked on request, and for the local collection."]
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
    #[serde(deserialize_with = "Option::deserialize")]
    #[doc = "Use `null` to check only on request. A new source is always downloaded once."]
    #[schema(minimum = 1, maximum = 10080, required = true)]
    pub interval_minutes: Option<i32>,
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

impl MappingResult {
    fn from_result(source: mappings::MappingResult, public_url: &PublicUrl) -> Self {
        Self {
            claim_id: source.claim_id,
            canonical_statement: source.canonical_statement,
            canonical_record: source.canonical_record,
            form: source.form,
            metadata: source.metadata,
            rejected: source.rejected,
            sources: source.sources,
            selected_source: source.selected_source,
            catalog_items: source
                .catalog_items
                .into_iter()
                .map(|item| MappingCatalogItem::from_item(item, public_url))
                .collect(),
        }
    }
}

impl MappingCatalogItem {
    fn from_item(source: mappings::MappingCatalogItem, public_url: &PublicUrl) -> Self {
        Self {
            artwork: Artwork::from_item(
                &source.artwork,
                source.source_id,
                &source.item_key,
                public_url,
            ),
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

impl MappingPage {
    pub(in crate::http) fn from_page(
        source: mappings::MappingPage,
        public_url: &PublicUrl,
    ) -> Self {
        Self {
            fingerprint: source.fingerprint,
            records: Unsigned64(source.records),
            active: Unsigned64(source.records - source.rejected),
            rejected: Unsigned64(source.rejected),
            items: source
                .items
                .into_iter()
                .map(|result| MappingResult::from_result(result, public_url))
                .collect(),
            next_cursor: source.next_cursor,
        }
    }
}

impl MappingCheck {
    pub(in crate::http) fn from_check(
        check: mappings::MappingCheck,
        public_url: &PublicUrl,
    ) -> Self {
        Self {
            record: check.record,
            form: check.form,
            entries: check
                .entries
                .into_iter()
                .map(|(reference, entry)| (reference, MappingEntry::from_entry(entry, public_url)))
                .collect(),
            diagnostics: check.diagnostics.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<mappings::MappingDiagnostic> for MappingDiagnostic {
    fn from(source: mappings::MappingDiagnostic) -> Self {
        Self {
            severity: source.severity,
            message: source.message,
            location: source.location,
        }
    }
}

impl MappingEntry {
    pub(in crate::http) fn from_entry(
        entry: mappings::MappingEntry,
        public_url: &PublicUrl,
    ) -> Self {
        Self {
            reference: entry.reference,
            title: entry.title,
            detail: entry
                .libraries
                .iter()
                .map(|library| {
                    format!(
                        "{} \u{00b7} {}",
                        library.source_name, library.connection_name
                    )
                })
                .collect::<Vec<_>>()
                .join(", "),
            artwork: Artwork::from_item(
                &entry.artwork,
                entry.source_id,
                &entry.item_key,
                public_url,
            ),
            link: None,
            parts: entry.parts.into_iter().map(Into::into).collect(),
            identifiers: entry.identifiers.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<mappings::MappingIdentifier> for MappingIdentifier {
    fn from(source: mappings::MappingIdentifier) -> Self {
        Self {
            reference: source.reference,
            parts: source.parts.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<mappings::MappingPart> for MappingPart {
    fn from(source: mappings::MappingPart) -> Self {
        Self {
            target: source.target,
            fields: source.fields.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<mappings::MappingField> for MappingField {
    fn from(source: mappings::MappingField) -> Self {
        Self {
            name: source.name,
            role: source.role.into(),
        }
    }
}

impl From<mappings::MappingFieldRole> for MappingFieldRole {
    fn from(source: mappings::MappingFieldRole) -> Self {
        match source {
            mappings::MappingFieldRole::Segment => Self::Segment,
            mappings::MappingFieldRole::Ordinal => Self::Ordinal,
        }
    }
}

impl From<mappings::MappingPositions> for MappingPositions {
    fn from(source: mappings::MappingPositions) -> Self {
        Self {
            rows: source.rows.into_iter().map(Into::into).collect(),
            next: source.next,
            complete: source.complete,
        }
    }
}

impl From<mappings::MappingPosition> for MappingPosition {
    fn from(source: mappings::MappingPosition) -> Self {
        Self {
            coordinates: source.coordinates,
            context: source.context,
            label: source.label,
            detail: source.detail,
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
