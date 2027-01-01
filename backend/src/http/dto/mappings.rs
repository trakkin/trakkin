use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use trakkin_mappings_language::StatementForm;
use trakkin_web::PublicUrl;
use utoipa::{IntoParams, ToSchema};

use super::{images::Artwork, timestamp};
use crate::models::mappings::{
    self, MappingDiagnostic, MappingIdentifier, MappingOperator, MappingPart, MappingSourceKind,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The selected record for a mapping claim.")]
pub(crate) struct MappingResult {
    /// Identifies the assertion independently of its notes.
    pub mapping_id: String,
    /// Normalized statement without annotations.
    pub canonical_statement: String,
    /// Full mapping text, including annotations.
    pub canonical_record: String,
    /// The canonical statement as a form.
    pub form: StatementForm,
    pub metadata: Vec<String>,
    pub rejected: bool,
    /// IDs of sources that contain the claim.
    pub sources: Vec<String>,
    /// Source that supplied the returned record.
    pub selected_source: String,
    /// One tracked item per matching reference, up to four references. Direct identifiers take precedence over positions in a sequence.
    pub catalog_items: Vec<MappingCatalogItem>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An example from your workspace, not evidence that a mapping is correct.")]
pub(crate) struct MappingCatalogItem {
    pub reference: String,
    /// True for a direct item identifier. Otherwise the reference identifies a sequence used by this item.
    pub direct: bool,
    pub connection_id: uuid::Uuid,
    pub connection_name: String,
    pub library_id: uuid::Uuid,
    pub library_name: String,
    pub item_key: String,
    pub title: String,
    pub artwork: Artwork,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A page of claims from one mapping snapshot.")]
pub(crate) struct MappingPage {
    pub fingerprint: String,
    /// Claims matching all filters across every page.
    pub records: u64,
    pub active: u64,
    pub rejected: u64,
    pub items: Vec<MappingResult>,
    /// Pass this opaque value as `cursor` without changing the filters.
    pub next_cursor: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Mapping text to check without saving it.",
    examples(json!({"text": "catalog.example://film/42 <=> archive.example://movie/7", "form": null}))
)]
pub struct CheckMappingRequest {
    /// Up to 1,000 mapping records. With `form`, the text supplies the notes for a single record.
    pub text: String,
    /// Replaces the statement of the record in `text`.
    pub form: Option<StatementForm>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The result of checking a mapping without saving it.")]
pub(crate) struct MappingCheck {
    /// Canonical mapping text. Null when the text cannot be read as mappings.
    #[schema(required = true)]
    pub record: Option<String>,
    /// The statement as a form. Null unless the text holds exactly one readable record.
    #[schema(required = true)]
    pub form: Option<StatementForm>,
    /// Catalog entries for the references in `form`, keyed by reference.
    pub entries: BTreeMap<String, MappingEntry>,
    pub diagnostics: Vec<MappingDiagnostic>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A tracked item from your catalog that a mapping can reference.")]
pub(crate) struct MappingEntry {
    pub reference: String,
    pub title: String,
    /// The libraries and connections that hold the item.
    pub detail: String,
    pub artwork: Artwork,
    #[schema(required = true)]
    pub link: Option<String>,
    /// Parts of the entry that a selection can narrow to, as seen in your catalog.
    pub parts: Vec<MappingPart>,
    /// Every identifier of the catalog item, its own first and then its alternates in matching order. Empty when the entry describes a single reference.
    pub identifiers: Vec<MappingIdentifier>,
}

#[derive(Clone, Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct MappingQuery {
    /// Return a conflict if this fingerprint no longer matches the current mappings.
    pub expected_fingerprint: Option<String>,
    /// Match claims present in this mapping source, even when another source supplies the selected record.
    pub source: Option<String>,
    /// Case-insensitive literal text to find in the canonical record, including its notes.
    pub search: Option<String>,
    /// Match the complete canonical statement without its notes or metadata.
    pub canonical_statement: Option<String>,
    /// Look up a claim by its exact ID.
    pub mapping_id: Option<String>,
    /// Match a relation and its negative form.
    pub operator: Option<MappingOperator>,
    /// Exact media reference on either side of a claim.
    pub endpoint: Option<String>,
    /// Only include claims with an endpoint in this workspace's catalog.
    #[serde(default)]
    pub catalog_only: bool,
    /// Maximum records per page. Defaults to 50. A large record can shorten the page.
    #[param(minimum = 1, maximum = 1000)]
    pub limit: Option<u32>,
    /// Use `nextCursor` from the previous page with the same filters.
    pub cursor: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct MappingEntriesQuery {
    /// Case-insensitive text to find in item titles, or an exact reference.
    pub search: String,
    /// Only include items from this library.
    pub library_id: Option<uuid::Uuid>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct MappingPositionsQuery {
    /// Reference of the entry.
    pub reference: String,
    /// Target of one of the entry's `parts`.
    pub target: String,
    /// Use `next` from the previous page.
    pub cursor: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Counts of distinct claims from enabled sources.")]
pub struct MappingState {
    /// Identifies the current records and source settings. Use it to guard the next edit.
    pub fingerprint: String,
    pub records: u64,
    /// Claims that are not rejected. An active claim may still conflict with another claim.
    pub active: u64,
    pub rejected: u64,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A local collection or a Git branch checked on a schedule.")]
pub struct MappingSource {
    pub id: String,
    /// Lower numbers take precedence, starting at zero.
    pub priority: u32,
    pub display_name: String,
    pub kind: MappingSourceKind,
    pub url: Option<String>,
    pub branch: Option<String>,
    /// `null` for a source that is only checked on request, and for the local collection.
    pub interval_minutes: Option<i32>,
    pub enabled: bool,
    /// Records kept locally, including those from a disabled source.
    pub cached_records: u64,
    /// Last imported Git commit or local edit ID.
    pub revision: Option<String>,
    #[schema(format = DateTime)]
    pub last_checked_at: Option<i64>,
    #[schema(format = DateTime)]
    pub check_started_at: Option<i64>,
    /// Last successful check, including checks with no new commit.
    #[schema(format = DateTime)]
    pub last_successful_check_at: Option<i64>,
    /// When the stored records were last updated.
    #[schema(format = DateTime)]
    pub last_updated_at: Option<i64>,
    #[schema(format = DateTime)]
    pub next_check_at: Option<i64>,
    pub consecutive_failures: u32,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Mapping sources in priority order, including disabled sources.")]
pub struct MappingSources {
    pub fingerprint: String,
    pub sources: Vec<MappingSource>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Settings for a Git repository. Trakkin follows one branch per source.")]
pub struct SaveMappingSourceRequest {
    /// Copy `fingerprint` from the last mapping page or state you read.
    pub expected_fingerprint: String,
    pub display_name: String,
    pub url: String,
    /// Short branch name, for example `main`.
    pub branch: String,
    #[serde(deserialize_with = "Option::deserialize")]
    /// Use `null` to check only on request. A new source is always downloaded once.
    #[schema(minimum = 1, maximum = 10080, required = true)]
    pub interval_minutes: Option<i32>,
    pub enabled: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Controls whether the source participates in mapping resolution.")]
pub struct UpdateMappingSourceEnabledRequest {
    /// Copy `fingerprint` from the last mapping page or state you read.
    pub expected_fingerprint: String,
    pub enabled: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Applies or removes a local exclusion for a claim.")]
pub struct DecideMappingRequest {
    /// Copy `fingerprint` from the last mapping page or state you read.
    pub expected_fingerprint: String,
    /// Set to true to exclude this claim, or false to remove an exclusion.
    pub rejected: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Protects an edit against intervening changes to mapping data or source settings."
)]
pub struct ExpectedFingerprintRequest {
    /// Copy `fingerprint` from the last mapping page or state you read.
    pub expected_fingerprint: String,
}

impl MappingResult {
    fn from_result(source: mappings::MappingResult, public_url: &PublicUrl) -> Self {
        Self {
            mapping_id: source.mapping_id,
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
                source.library_id,
                &source.item_key,
                public_url,
            ),
            reference: source.reference,
            direct: source.direct,
            connection_id: source.connection_id,
            connection_name: source.connection_name,
            library_id: source.library_id,
            library_name: source.library_name,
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
            records: source.records,
            active: source.records - source.rejected,
            rejected: source.rejected,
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
            diagnostics: check.diagnostics,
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
                        library.library_name, library.connection_name
                    )
                })
                .collect::<Vec<_>>()
                .join(", "),
            artwork: Artwork::from_item(
                &entry.artwork,
                entry.library_id,
                &entry.item_key,
                public_url,
            ),
            link: None,
            parts: entry.parts,
            identifiers: entry.identifiers,
        }
    }
}

impl From<mappings::MappingState> for MappingState {
    fn from(snapshot: mappings::MappingState) -> Self {
        Self {
            fingerprint: snapshot.fingerprint,
            records: snapshot.records,
            active: snapshot.active,
            rejected: snapshot.rejected,
        }
    }
}

impl From<mappings::MappingSource> for MappingSource {
    fn from(status: mappings::MappingSource) -> Self {
        Self {
            id: status.id,
            priority: status.priority,
            display_name: status.display_name,
            kind: status.kind,
            url: status.url,
            branch: status.branch,
            interval_minutes: status.interval_minutes,
            enabled: status.enabled,
            cached_records: status.cached_records,
            revision: status.revision,
            last_checked_at: status.last_checked_at.map(timestamp),
            check_started_at: status.check_started_at.map(timestamp),
            last_successful_check_at: status.last_successful_check_at.map(timestamp),
            last_updated_at: status.last_updated_at.map(timestamp),
            next_check_at: status.next_check_at.map(timestamp),
            consecutive_failures: status.consecutive_failures,
            last_error: status.last_error,
        }
    }
}
