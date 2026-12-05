use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    models::{
        catalog::{self, Field},
        value::ScalarValue,
    },
    storage::catalog as browse,
};

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, ToSchema,
)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "A group of data to synchronize. For example, `dates` covers start and finish dates."
)]
pub(crate) enum Selection {
    #[default]
    Progress,
    Rating,
    Status,
    Dates,
    Completions,
    History,
    Membership,
    Notes,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The last catalog observation of a provider item. A matching title alone does not identify the same content in another library."
)]
pub(crate) struct Item {
    #[doc = "Provider key within this source. Use the raw key in filters and hex-encode it in paths."]
    pub key: String,
    #[doc = "Key of the parent in the same library. Null for a root item."]
    pub parent: Option<String>,
    #[doc = "ID of the matching entry in the library profile's `capabilityProfiles`."]
    pub capability_profile: String,
    pub title: String,
    #[doc = "Numeric sort key within the hierarchy."]
    pub order: Vec<i64>,
    #[doc = "Provider attributes keyed by field name."]
    pub metadata: BTreeMap<String, MetadataField>,
    pub artwork: Vec<Artwork>,
    #[doc = "References that identify the content or its position in a sequence."]
    pub addresses: Vec<ContentAddress>,
    #[doc = "Equivalent references or selections in other namespaces, most preferred first. Synchronization matches through the first that connects to the other libraries when the item's own addresses do not."]
    pub alternates: Vec<ContentAddress>,
    pub extents: Vec<Extent>,
    #[doc = "The provider's tracking state, if known."]
    pub state: Option<State>,
    #[serde(default)]
    pub rating_scale: Option<RatingScale>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "How synchronization identifies a catalog item.")]
pub(crate) struct ItemIdentifiers {
    #[doc = "References in the namespaces the library is authoritative for."]
    pub own: Vec<ItemIdentifier>,
    #[doc = "Equivalents in other namespaces, in the order synchronization tries them when the item's own references do not connect to the other libraries. Ignored namespaces are omitted."]
    pub alternates: Vec<ItemIdentifier>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A reference or selection that can identify a catalog item.")]
pub(crate) struct ItemIdentifier {
    pub address: String,
    #[doc = "The reference the address belongs to."]
    pub root: String,
    #[doc = "An active mapping uses the root reference."]
    pub mapped: bool,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The order in which a library's alternate identifiers are tried for matching."
)]
pub(crate) struct IdentifierSettings {
    #[doc = "Namespaces tried first, in this order. Other namespaces keep the provider's order."]
    pub preferred: Vec<String>,
    #[doc = "Namespaces never used for matching."]
    pub ignored: Vec<String>,
    #[doc = "Namespaces among the library's alternates, with the number of items that have one."]
    pub namespaces: Vec<IdentifierNamespace>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A namespace among a library's alternate identifiers.")]
pub(crate) struct IdentifierNamespace {
    pub namespace: String,
    pub items: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schema(
    description = "A reference identifies a work. A selection identifies part of one. A counter ties progress to an axis."
)]
pub(crate) enum ContentAddress {
    Reference { reference: String },
    Selection { selection: String },
    Counter(ProgressCounter),
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A progress field measured in native ticks. The counter and its extent use ticksPerUnit ticks per unit of the named mapping axis."
)]
pub(crate) struct ProgressCounter {
    pub reference: String,
    pub axis: String,
    pub field: String,
    #[schema(value_type = u32, minimum = 1)]
    pub ticks_per_unit: NonZeroU32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(
    description = "A named provider attribute. A field can have several values, such as the genres of a film."
)]
pub(crate) struct MetadataField {
    pub label: String,
    pub values: Vec<ScalarValue>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An image associated with a catalog item.")]
pub(crate) struct Artwork {
    #[doc = "Namespace of the artwork key, which can differ from the catalog namespace."]
    pub namespace: String,
    #[doc = "Encode the UTF-8 key as hex when fetching the image."]
    pub key: String,
    pub kind: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "The known size of a sequence, measured along one axis.")]
pub(crate) struct Extent {
    #[doc = "The unit being counted, such as episodes or chapters."]
    pub axis: String,
    pub count: u32,
    #[doc = "Whether the count represents the entire sequence."]
    pub complete: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "What the provider last reported for this item.")]
pub(crate) struct State {
    #[doc = "Whether the item belongs to the user's library."]
    pub tracked: bool,
    #[doc = "An absent field is unknown. A field with a null value is known to be blank."]
    pub fields: Vec<FieldValue>,
    #[doc = "Opaque provider revision used to detect concurrent changes when supported."]
    pub revision: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "A single observation or requested change. The `value` key is required even when its value is null."
)]
pub(crate) struct FieldValue {
    pub field: Field,
    #[serde(deserialize_with = "Option::deserialize")]
    #[doc = "Null means a confirmed blank in an observation and an explicit request to clear the field in an edit."]
    #[schema(required = true)]
    pub value: Option<ItemValue>,
    #[doc = "When the provider says this value changed, in Unix milliseconds. Omit on edits."]
    pub changed_at: Option<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, ToSchema)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[schema(
    description = "The value kind depends on the field. Ratings use decimal strings, dates use `YYYY-MM-DD`, and instants use Unix milliseconds."
)]
pub(crate) enum ItemValue {
    Flag(bool),
    Text(String),
    Count(u32),
    Status(Status),
    Rating(String),
    Date(String),
    Instant(i64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "The user's tracking status for an item, independent of whether the item is still being released."
)]
pub(crate) enum Status {
    Planning,
    Active,
    Paused,
    Dropped,
    Completed,
    Repeating,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The operations the provider supports for a library. Check the item's capability profile for field-level permissions."
)]
pub(crate) struct Profile {
    pub capability_profiles: Vec<CapabilityProfile>,
    pub lookup_namespaces: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub identity_namespaces: BTreeSet<String>,
    #[doc = "Maximum writes per provider request. Zero means the library is read-only."]
    pub maximum_writes: u32,
    pub mutation: Option<MutationContract>,
    #[doc = "The provider can return individual history events."]
    pub list_events: bool,
    pub write_events: bool,
    #[doc = "The provider can report changes while Trakkin is listening."]
    pub watch: bool,
    #[doc = "The provider can receive change notifications through a callback URL."]
    pub callbacks: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[doc = "Other channels a write may change, keyed by the channel being written."]
    pub write_effects: BTreeMap<Selection, WriteEffect>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Side effects of writing a channel on this library.")]
pub(crate) struct WriteEffect {
    pub affects: BTreeSet<Selection>,
    #[doc = "Provider-supplied description, without the destination name."]
    pub description: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Guarantees the provider makes when accepting a write.")]
pub(crate) struct MutationContract {
    #[doc = "The provider checks the expected revision before writing."]
    pub checks_revision: bool,
    #[doc = "The requested changes to one item succeed or fail together."]
    pub atomic: bool,
    #[doc = "Resubmitting the same operation ID does not apply the change twice."]
    pub deduplicates_operations: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Capabilities shared by items with the same `capabilityProfile` ID.")]
pub(crate) struct CapabilityProfile {
    pub id: String,
    pub fields: Vec<FieldProfile>,
    #[doc = "Whether the provider can add an untracked item to the library."]
    pub creatable: bool,
    pub removable: bool,
    #[doc = "Whether this type of item accepts new history events."]
    pub append_history: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A source-local list. Its optional semantic role describes the list and never selects a synchronization route."
)]
pub(crate) struct ListProfile {
    pub label: String,
    pub semantic: Option<String>,
    pub removable: bool,
    pub auto_consumed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Permissions for one field on an item. For membership, writable allows additions and list.removable allows removals."
)]
pub(crate) struct FieldProfile {
    pub field: Field,
    pub writable: bool,
    #[doc = "Whether a write can explicitly clear the value."]
    pub clearable: bool,
    pub list: Option<ListProfile>,
    #[doc = "Maximum number of Unicode scalar values in a note."]
    pub note_limit: Option<u32>,
    #[doc = "For ratings, the range and step accepted by this provider."]
    pub scale: Option<RatingScale>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, ToSchema)]
#[schema(
    description = "Rating bounds and step are decimal strings. `minimum_exclusive` indicates that the lower bound itself is not a valid rating."
)]
pub(crate) struct RatingScale {
    pub minimum: String,
    pub minimum_exclusive: bool,
    pub maximum: String,
    pub step: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "An occurrence in the provider's history. Two occurrences can have the same time."
)]
pub(crate) struct Event {
    #[doc = "The provider's identifier for this occurrence, when available."]
    pub id: Option<String>,
    #[doc = "Provider item key in the source library."]
    pub item: Option<String>,
    #[doc = "Content references associated with the occurrence."]
    pub references: Vec<String>,
    pub kind: EventKind,
    pub time: Moment,
    pub progress: Option<Progress>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "What happened at the recorded time. A progress event can include the position reached."
)]
pub(crate) enum EventKind {
    Started,
    Progressed,
    Completed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[schema(
    description = "An exact Unix time in milliseconds or a calendar date in `YYYY-MM-DD` format when no time is known."
)]
pub(crate) enum Moment {
    Instant(i64),
    Date(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(description = "A position expressed as a count along an axis, such as 12 episodes.")]
pub(crate) struct Progress {
    pub axis: String,
    pub count: u32,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "History for a single item, most recent first.")]
pub(crate) struct EventPage {
    pub events: Vec<CatalogEvent>,
    #[doc = "Pass as `before` to fetch older events."]
    pub next_cursor: Option<Uuid>,
}

#[derive(Serialize, ToSchema)]
#[schema(
    description = "A stored history occurrence. Its local UUID is separate from the provider's event ID."
)]
pub(crate) struct CatalogEvent {
    pub id: Uuid,
    pub event: Event,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "One page of tracked items in a library.")]
pub(crate) struct Page {
    pub entries: Vec<Entry>,
    #[doc = "Pass as `cursor` to continue browsing. Null on the last page."]
    pub next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An item with enough information to navigate its position in the library.")]
pub(crate) struct Entry {
    pub item: Item,
    #[doc = "Whether the item has tracked children."]
    pub has_children: bool,
    #[doc = "Parent chain returned for a search across levels."]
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

impl From<catalog::Selection> for Selection {
    fn from(source: catalog::Selection) -> Self {
        match source {
            catalog::Selection::Progress => Self::Progress,
            catalog::Selection::Rating => Self::Rating,
            catalog::Selection::Status => Self::Status,
            catalog::Selection::Dates => Self::Dates,
            catalog::Selection::Completions => Self::Completions,
            catalog::Selection::History => Self::History,
            catalog::Selection::Membership => Self::Membership,
            catalog::Selection::Notes => Self::Notes,
        }
    }
}

impl From<Selection> for catalog::Selection {
    fn from(source: Selection) -> Self {
        match source {
            Selection::Progress => Self::Progress,
            Selection::Rating => Self::Rating,
            Selection::Status => Self::Status,
            Selection::Dates => Self::Dates,
            Selection::Completions => Self::Completions,
            Selection::History => Self::History,
            Selection::Membership => Self::Membership,
            Selection::Notes => Self::Notes,
        }
    }
}

impl From<catalog::Item> for Item {
    fn from(source: catalog::Item) -> Self {
        Self {
            key: source.key,
            parent: source.parent,
            capability_profile: source.capability_profile,
            title: source.title,
            order: source.order,
            metadata: source
                .metadata
                .into_iter()
                .map(|(key, value)| (key, value.into()))
                .collect(),
            artwork: source.artwork.into_iter().map(Into::into).collect(),
            addresses: source.addresses.into_iter().map(Into::into).collect(),
            alternates: source.alternates.into_iter().map(Into::into).collect(),
            extents: source.extents.into_iter().map(Into::into).collect(),
            state: source.state.map(Into::into),
            rating_scale: source.rating_scale.map(Into::into),
        }
    }
}

impl From<catalog::IdentifierSettings> for IdentifierSettings {
    fn from(source: catalog::IdentifierSettings) -> Self {
        Self {
            preferred: source.precedence.preferred,
            ignored: source.precedence.ignored.into_iter().collect(),
            namespaces: source
                .namespaces
                .into_iter()
                .map(|namespace| IdentifierNamespace {
                    namespace: namespace.namespace,
                    items: namespace.items,
                })
                .collect(),
        }
    }
}

impl From<catalog::ContentAddress> for ContentAddress {
    fn from(source: catalog::ContentAddress) -> Self {
        match source {
            catalog::ContentAddress::Reference { reference } => Self::Reference { reference },
            catalog::ContentAddress::Selection { selection } => Self::Selection { selection },
            catalog::ContentAddress::Counter(value) => Self::Counter(value.into()),
        }
    }
}

impl From<catalog::ProgressCounter> for ProgressCounter {
    fn from(source: catalog::ProgressCounter) -> Self {
        Self {
            reference: source.reference,
            axis: source.axis,
            field: source.field,
            ticks_per_unit: source.ticks_per_unit,
        }
    }
}

impl From<catalog::MetadataField> for MetadataField {
    fn from(source: catalog::MetadataField) -> Self {
        Self {
            label: source.label,
            values: source.values,
        }
    }
}

impl From<catalog::Artwork> for Artwork {
    fn from(source: catalog::Artwork) -> Self {
        Self {
            namespace: source.namespace,
            key: source.key,
            kind: source.kind,
        }
    }
}

impl From<catalog::Extent> for Extent {
    fn from(source: catalog::Extent) -> Self {
        Self {
            axis: source.axis,
            count: source.count,
            complete: source.complete,
        }
    }
}

impl From<catalog::State> for State {
    fn from(source: catalog::State) -> Self {
        Self {
            tracked: source.tracked,
            fields: source.fields.into_iter().map(Into::into).collect(),
            revision: source.revision,
        }
    }
}

impl From<catalog::FieldValue> for FieldValue {
    fn from(source: catalog::FieldValue) -> Self {
        Self {
            field: source.field,
            value: source.value.map(Into::into),
            changed_at: source.changed_at,
        }
    }
}

impl From<FieldValue> for catalog::FieldValue {
    fn from(source: FieldValue) -> Self {
        Self {
            field: source.field,
            value: source.value.map(Into::into),
            changed_at: source.changed_at,
        }
    }
}

impl From<catalog::ItemValue> for ItemValue {
    fn from(source: catalog::ItemValue) -> Self {
        match source {
            catalog::ItemValue::Flag(value) => Self::Flag(value),
            catalog::ItemValue::Text(value) => Self::Text(value),
            catalog::ItemValue::Count(value) => Self::Count(value),
            catalog::ItemValue::Status(value) => Self::Status(value.into()),
            catalog::ItemValue::Rating(value) => Self::Rating(value),
            catalog::ItemValue::Date(value) => Self::Date(value),
            catalog::ItemValue::Instant(value) => Self::Instant(value),
        }
    }
}

impl From<ItemValue> for catalog::ItemValue {
    fn from(source: ItemValue) -> Self {
        match source {
            ItemValue::Flag(value) => Self::Flag(value),
            ItemValue::Text(value) => Self::Text(value),
            ItemValue::Count(value) => Self::Count(value),
            ItemValue::Status(value) => Self::Status(value.into()),
            ItemValue::Rating(value) => Self::Rating(value),
            ItemValue::Date(value) => Self::Date(value),
            ItemValue::Instant(value) => Self::Instant(value),
        }
    }
}

impl From<catalog::Status> for Status {
    fn from(source: catalog::Status) -> Self {
        match source {
            catalog::Status::Planning => Self::Planning,
            catalog::Status::Active => Self::Active,
            catalog::Status::Paused => Self::Paused,
            catalog::Status::Dropped => Self::Dropped,
            catalog::Status::Completed => Self::Completed,
            catalog::Status::Repeating => Self::Repeating,
        }
    }
}

impl From<Status> for catalog::Status {
    fn from(source: Status) -> Self {
        match source {
            Status::Planning => Self::Planning,
            Status::Active => Self::Active,
            Status::Paused => Self::Paused,
            Status::Dropped => Self::Dropped,
            Status::Completed => Self::Completed,
            Status::Repeating => Self::Repeating,
        }
    }
}

impl From<catalog::Profile> for Profile {
    fn from(source: catalog::Profile) -> Self {
        Self {
            capability_profiles: source
                .capability_profiles
                .into_iter()
                .map(Into::into)
                .collect(),
            lookup_namespaces: source.lookup_namespaces,
            identity_namespaces: source.identity_namespaces,
            maximum_writes: source.maximum_writes,
            mutation: source.mutation.map(Into::into),
            list_events: source.list_events,
            write_events: source.write_events,
            watch: source.watch,
            callbacks: source.callbacks,
            write_effects: source
                .write_effects
                .into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect(),
        }
    }
}

impl From<catalog::WriteEffect> for WriteEffect {
    fn from(source: catalog::WriteEffect) -> Self {
        Self {
            affects: source.affects.into_iter().map(Into::into).collect(),
            description: source.description,
        }
    }
}

impl From<catalog::MutationContract> for MutationContract {
    fn from(source: catalog::MutationContract) -> Self {
        Self {
            checks_revision: source.checks_revision,
            atomic: source.atomic,
            deduplicates_operations: source.deduplicates_operations,
        }
    }
}

impl From<catalog::CapabilityProfile> for CapabilityProfile {
    fn from(source: catalog::CapabilityProfile) -> Self {
        Self {
            id: source.id,
            fields: source.fields.into_iter().map(Into::into).collect(),
            creatable: source.creatable,
            removable: source.removable,
            append_history: source.append_history,
        }
    }
}

impl From<catalog::ListProfile> for ListProfile {
    fn from(source: catalog::ListProfile) -> Self {
        Self {
            label: source.label,
            semantic: source.semantic,
            removable: source.removable,
            auto_consumed: source.auto_consumed,
        }
    }
}

impl From<catalog::FieldProfile> for FieldProfile {
    fn from(source: catalog::FieldProfile) -> Self {
        Self {
            field: source.field,
            writable: source.writable,
            clearable: source.clearable,
            list: source.list.map(Into::into),
            note_limit: source.note_limit,
            scale: source.scale.map(Into::into),
        }
    }
}

impl From<catalog::RatingScale> for RatingScale {
    fn from(source: catalog::RatingScale) -> Self {
        Self {
            minimum: source.minimum,
            minimum_exclusive: source.minimum_exclusive,
            maximum: source.maximum,
            step: source.step,
        }
    }
}

impl From<catalog::Event> for Event {
    fn from(source: catalog::Event) -> Self {
        Self {
            id: source.id,
            item: source.item,
            references: source.references,
            kind: source.kind.into(),
            time: source.time.into(),
            progress: source.progress.map(Into::into),
        }
    }
}

impl From<catalog::EventKind> for EventKind {
    fn from(source: catalog::EventKind) -> Self {
        match source {
            catalog::EventKind::Started => Self::Started,
            catalog::EventKind::Progressed => Self::Progressed,
            catalog::EventKind::Completed => Self::Completed,
        }
    }
}

impl From<catalog::Moment> for Moment {
    fn from(source: catalog::Moment) -> Self {
        match source {
            catalog::Moment::Instant(value) => Self::Instant(value),
            catalog::Moment::Date(value) => Self::Date(value),
        }
    }
}

impl From<catalog::Progress> for Progress {
    fn from(source: catalog::Progress) -> Self {
        Self {
            axis: source.axis,
            count: source.count,
        }
    }
}

impl From<catalog::EventPage> for EventPage {
    fn from(source: catalog::EventPage) -> Self {
        Self {
            events: source.events.into_iter().map(Into::into).collect(),
            next_cursor: source.next_cursor,
        }
    }
}

impl From<catalog::CatalogEvent> for CatalogEvent {
    fn from(source: catalog::CatalogEvent) -> Self {
        Self {
            id: source.id,
            event: source.event.into(),
        }
    }
}

impl From<browse::Page> for Page {
    fn from(source: browse::Page) -> Self {
        Self {
            entries: source.entries.into_iter().map(Into::into).collect(),
            next_cursor: source.next_cursor,
        }
    }
}

impl From<browse::Entry> for Entry {
    fn from(source: browse::Entry) -> Self {
        Self {
            item: source.item.into(),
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
