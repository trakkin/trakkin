use std::collections::BTreeMap;

use serde::Serialize;
use trakkin_web::PublicUrl;
use utoipa::ToSchema;
use uuid::Uuid;

use super::images::Artwork;
use crate::{
    models::catalog::{
        self, ContentAddress, Extent, IdentifierNamespace, MetadataField, RatingScale, State,
    },
    storage::catalog as browse,
};

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The last catalog observation of a provider item. A matching title alone does not identify the same content in another library."
)]
pub(crate) struct Item {
    /// Provider key within this library. Use the raw key in filters and hex-encode it in paths.
    pub key: String,
    /// Key of the parent in the same library. Null for a root item.
    pub parent: Option<String>,
    /// ID of the matching entry in the library profile's `capabilityProfiles`.
    pub capability_profile: String,
    pub title: String,
    /// Numeric sort key within the hierarchy.
    pub order: Vec<i64>,
    /// Provider attributes keyed by field name.
    pub metadata: BTreeMap<String, MetadataField>,
    pub artwork: Artwork,
    /// References that identify the content or its position in a sequence.
    pub addresses: Vec<ContentAddress>,
    /// Equivalent references or channels in other namespaces, most preferred first. Synchronization matches through the first that connects to the other libraries when the item's own addresses do not.
    pub alternates: Vec<ContentAddress>,
    pub extents: Vec<Extent>,
    /// The provider's tracking state, if known.
    pub state: Option<State>,
    #[serde(default)]
    pub rating_scale: Option<RatingScale>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "How synchronization identifies a catalog item.")]
pub(crate) struct ItemIdentifiers {
    /// References in the namespaces the library is authoritative for.
    pub own: Vec<ItemIdentifier>,
    /// Equivalents in other namespaces, in the order synchronization tries them when the item's own references do not connect to the other libraries. Ignored namespaces are omitted.
    pub alternates: Vec<ItemIdentifier>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A reference or selection that can identify a catalog item.")]
pub(crate) struct ItemIdentifier {
    pub address: String,
    /// The reference the address belongs to.
    pub root: String,
    /// An active mapping uses the root reference.
    pub mapped: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The order in which a library's alternate identifiers are tried for matching."
)]
pub(crate) struct IdentifierSettings {
    /// Namespaces tried first, in this order. Other namespaces keep the provider's order.
    pub preferred: Vec<String>,
    /// Namespaces never used for matching.
    pub ignored: Vec<String>,
    /// Namespaces among the library's alternates, with the number of items that have one.
    pub namespaces: Vec<IdentifierNamespace>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "One page of tracked items in a library.")]
pub(crate) struct CatalogPage {
    pub entries: Vec<CatalogEntry>,
    /// Pass as `cursor` to continue browsing. Null on the last page.
    pub next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An item with enough information to navigate its position in the library.")]
pub(crate) struct CatalogEntry {
    pub item: Item,
    /// Whether the item has tracked children.
    pub has_children: bool,
    /// Parent chain returned for a search across levels.
    pub ancestors: Vec<Ancestor>,
}

#[derive(Serialize, ToSchema)]
#[schema(
    description = "A parent in the path to a catalog item. Use its raw key as the `parent` query parameter."
)]
pub(crate) struct Ancestor {
    pub key: String,
    pub title: String,
}

impl Item {
    pub(in crate::http) fn from_item(
        source: catalog::Item,
        library_id: Uuid,
        public_url: &PublicUrl,
    ) -> Self {
        Self {
            artwork: Artwork::from_item(&source.artwork, library_id, &source.key, public_url),
            key: source.key,
            parent: source.parent,
            capability_profile: source.capability_profile,
            title: source.title,
            order: source.order,
            metadata: source.metadata,
            addresses: source.addresses,
            alternates: source.alternates,
            extents: source.extents,
            state: source.state,
            rating_scale: source.rating_scale,
        }
    }
}

impl From<catalog::IdentifierSettings> for IdentifierSettings {
    fn from(source: catalog::IdentifierSettings) -> Self {
        Self {
            preferred: source.precedence.preferred,
            ignored: source.precedence.ignored.into_iter().collect(),
            namespaces: source.namespaces,
        }
    }
}

impl CatalogPage {
    pub(in crate::http) fn from_page(
        source: browse::Page,
        library_id: Uuid,
        public_url: &PublicUrl,
    ) -> Self {
        Self {
            entries: source
                .entries
                .into_iter()
                .map(|entry| CatalogEntry::from_entry(entry, library_id, public_url))
                .collect(),
            next_cursor: source.next_cursor,
        }
    }
}

impl CatalogEntry {
    fn from_entry(source: browse::Entry, library_id: Uuid, public_url: &PublicUrl) -> Self {
        Self {
            item: Item::from_item(source.item, library_id, public_url),
            has_children: source.has_children,
            ancestors: source.ancestors.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<browse::Ancestor> for Ancestor {
    fn from(source: browse::Ancestor) -> Self {
        Self {
            key: source.key,
            title: source.title,
        }
    }
}
