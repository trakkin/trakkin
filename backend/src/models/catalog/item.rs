use std::{
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use trakkin_provider_sdk::common::ScalarValue;
use uuid::Uuid;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LibraryTarget {
    pub id: Uuid,
    pub connection: Uuid,
    pub provider: String,
    pub artifact: Uuid,
    pub namespace: String,
    pub key: String,
    pub revision: i64,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    PartialEq,
    Ord,
    PartialOrd,
    Deserialize,
    Serialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "A group of data to synchronize. For example, `dates` covers start and finish dates."
)]
pub enum Channel {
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

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub key: String,
    pub parent: Option<String>,
    pub capability_profile: String,
    pub title: String,
    pub order: Vec<i64>,
    pub metadata: BTreeMap<String, MetadataField>,
    pub artwork: Artwork,
    pub addresses: Vec<ContentAddress>,
    pub alternates: Vec<ContentAddress>,
    pub extents: Vec<Extent>,
    pub state: Option<State>,
    #[serde(default)]
    pub rating_scale: Option<RatingScale>,
    #[serde(skip)]
    pub anchors: BTreeMap<Uuid, ContentAddress>,
    #[serde(skip)]
    pub blocked: BTreeSet<Uuid>,
    #[serde(skip)]
    pub trusted: BTreeSet<String>,
    #[serde(skip)]
    pub upstream: BTreeMap<Field, crate::models::sync::Contributor>,
}

#[derive(
    Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, utoipa::ToSchema,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schema(
    description = "A reference identifies a work. A selection identifies part of one. A counter ties progress to an axis."
)]
pub enum ContentAddress {
    Reference { reference: String },
    Selection { selection: String },
    Counter(ProgressCounter),
}

#[derive(
    Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A progress field measured in native ticks. The counter and its extent use ticksPerUnit ticks per unit of the named mapping axis."
)]
pub struct ProgressCounter {
    pub reference: String,
    pub axis: String,
    pub field: String,
    #[schema(value_type = u32, minimum = 1)]
    pub ticks_per_unit: NonZeroU32,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[schema(
    description = "A named provider attribute. A field can have several values, such as the genres of a film."
)]
pub struct MetadataField {
    pub label: String,
    pub values: Vec<ScalarValue>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ArtworkShape {
    Portrait,
    Landscape,
    Square,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct Artwork {
    pub portrait: Option<String>,
    pub landscape: Option<String>,
    pub square: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[schema(description = "The known size of a sequence, measured along one axis.")]
pub struct Extent {
    /// The unit being counted, such as episodes or chapters.
    pub axis: String,
    pub count: u32,
    /// Whether the count represents the entire sequence.
    pub complete: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "What the provider last reported for this item.")]
pub struct State {
    /// Whether the item belongs to the user's library.
    pub tracked: bool,
    /// An absent field is unknown. A field with a null value is known to be blank.
    pub fields: Vec<FieldValue>,
    /// Opaque provider revision used to detect concurrent changes when supported.
    pub revision: Option<String>,
}

#[derive(
    Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "A single observation or requested change. The `value` key is required even when its value is null."
)]
pub struct FieldValue {
    pub field: Field,
    #[serde(deserialize_with = "Option::deserialize")]
    /// Null means a confirmed blank in an observation and an explicit request to clear the field in an edit.
    #[schema(required = true)]
    pub value: Option<ItemValue>,
    /// When the provider says this value changed, in Unix milliseconds. Omit on edits.
    pub changed_at: Option<i64>,
}

#[derive(
    Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, utoipa::ToSchema,
)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schema(
    description = "Identifies a tracking field. `progress` includes its axis. `named_flag` and `named_count` are read-only fields identified by a namespaced reference."
)]
pub enum Field {
    Tracking,
    NamedFlag { reference: String },
    NamedCount { reference: String },
    Membership { list: String },
    Note,
    Completed,
    Completions,
    Progress { axis: String },
    Status,
    Rating,
    Started,
    Finished,
}

#[derive(
    Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, utoipa::ToSchema,
)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
#[schema(
    description = "The value kind depends on the field. Ratings use decimal strings, dates use `YYYY-MM-DD`, and instants use Unix milliseconds."
)]
pub enum ItemValue {
    Flag(bool),
    Text(String),
    Count(u32),
    Status(Status),
    Rating(String),
    Date(String),
    Instant(i64),
}

#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "The user's tracking status for an item, independent of whether the item is still being released."
)]
pub enum Status {
    Planning,
    Active,
    Paused,
    Dropped,
    Completed,
    Repeating,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The operations the provider supports for a library. Check the item's capability profile for field-level permissions."
)]
pub struct Profile {
    pub capability_profiles: Vec<CapabilityProfile>,
    pub lookup_namespaces: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub identity_namespaces: BTreeSet<String>,
    /// Maximum writes per provider request. Zero means the library is read-only.
    pub maximum_writes: u32,
    pub mutation: Option<MutationContract>,
    /// The provider can return individual history events.
    pub list_events: bool,
    pub write_events: bool,
    #[serde(default)]
    pub first_watch_only: bool,
    #[serde(default)]
    /// What Trakkin does to follow the library between scans, such as `asks for new plays every 45 seconds`. Null if the provider can't.
    pub follow: Option<String>,
    /// Delay after a full scan before scanning again in automatic mode. Null means one day.
    #[serde(default)]
    pub scan_interval_seconds: Option<u32>,
    /// The provider can receive change notifications through a callback URL.
    pub callbacks: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    /// Other channels a write may change, keyed by the channel being written.
    pub write_effects: BTreeMap<Channel, WriteEffect>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IdentifierPrecedence {
    pub preferred: Vec<String>,
    pub ignored: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct IdentifierSettings {
    pub precedence: IdentifierPrecedence,
    pub namespaces: Vec<IdentifierNamespace>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, utoipa::ToSchema)]
#[schema(description = "A namespace among a library's alternate identifiers.")]
pub struct IdentifierNamespace {
    pub namespace: String,
    pub items: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Side effects of writing a channel on this library.")]
pub struct WriteEffect {
    pub affects: BTreeSet<Channel>,
    /// Provider-supplied description, without the destination name.
    pub description: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Guarantees the provider makes when accepting a write.")]
pub struct MutationContract {
    /// The provider checks the expected revision before writing.
    pub checks_revision: bool,
    /// The requested changes to one item succeed or fail together.
    pub atomic: bool,
    /// Resubmitting the same operation ID does not apply the change twice.
    pub deduplicates_operations: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Capabilities shared by items with the same `capabilityProfile` ID.")]
pub struct CapabilityProfile {
    pub id: String,
    pub fields: Vec<FieldProfile>,
    /// Whether the provider can add an untracked item to the library.
    pub creatable: bool,
    pub removable: bool,
    /// Whether this type of item accepts new history events.
    pub append_history: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A source-local list. Its optional semantic role describes the list and never selects a synchronization route."
)]
pub struct ListProfile {
    pub label: String,
    pub semantic: Option<String>,
    pub removable: bool,
    pub auto_consumed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Permissions for one field on an item. For membership, writable allows additions and list.removable allows removals."
)]
pub struct FieldProfile {
    pub field: Field,
    pub writable: bool,
    /// Whether a write can explicitly clear the value.
    pub clearable: bool,
    pub list: Option<ListProfile>,
    /// Maximum number of Unicode scalar values in a note.
    pub note_limit: Option<u32>,
    /// For ratings, the range and step accepted by this provider.
    pub scale: Option<RatingScale>,
}

#[derive(
    Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Rating bounds and step are decimal strings. `minimumExclusive` indicates that the lower bound itself is not a valid rating."
)]
pub struct RatingScale {
    pub minimum: String,
    pub minimum_exclusive: bool,
    pub maximum: String,
    pub step: String,
}

impl Item {
    pub fn interpretation(&self) -> String {
        let addresses = self.identity_addresses();
        let alternates = &self.alternates;
        // The count of an incomplete extent can be the person's own progress, which writes change.
        let mut extents = self
            .extents
            .iter()
            .filter(|extent| extent.complete)
            .map(|extent| (&extent.axis, extent.count))
            .collect::<Vec<_>>();
        extents.sort_unstable();
        let identity = (
            &self.key,
            &self.capability_profile,
            addresses,
            alternates,
            extents,
            &self.rating_scale,
        );
        hex::encode(Sha256::digest(
            serde_json::to_vec(&identity).expect("item identity serializes"),
        ))
    }

    pub fn same_interpretation(&self, other: &Self) -> bool {
        self.capability_profile == other.capability_profile
            && self.same_content(other)
            && self.rating_scale == other.rating_scale
    }

    fn identity_addresses(&self) -> BTreeSet<&ContentAddress> {
        self.addresses.iter().collect()
    }

    pub fn same_content(&self, other: &Self) -> bool {
        self.identity_addresses() == other.identity_addresses()
            && self.alternates == other.alternates
            && self
                .extents
                .iter()
                .filter(|extent| extent.complete)
                .all(|extent| other.extents.contains(extent))
            && other
                .extents
                .iter()
                .filter(|extent| extent.complete)
                .all(|extent| self.extents.contains(extent))
    }

    pub fn address_roots(&self) -> BTreeSet<String> {
        Self::roots(self.addresses.iter().chain(&self.alternates))
    }

    pub fn identity_roots(&self) -> BTreeSet<String> {
        Self::roots(self.addresses.iter().chain(self.anchors.values()))
    }

    pub fn matched_via(&self, counterpart: &Uuid) -> Option<String> {
        self.anchors
            .get(counterpart)
            .map(|anchor| anchor.location().to_owned())
    }

    fn roots<'a>(addresses: impl Iterator<Item = &'a ContentAddress>) -> BTreeSet<String> {
        addresses
            .filter_map(ContentAddress::root)
            .map(std::borrow::Cow::into_owned)
            .collect()
    }

    pub fn references(&self) -> impl Iterator<Item = &str> {
        self.addresses.iter().filter_map(|address| match address {
            ContentAddress::Reference { reference } => Some(reference.as_str()),
            _ => None,
        })
    }

    pub(crate) fn scaled_counter(&self, field: &Field) -> Option<&ProgressCounter> {
        let Field::Progress { axis } = field else {
            return None;
        };
        self.counters()
            .find(|counter| counter.field == *axis && counter.ticks_per_unit.get() > 1)
    }

    pub(crate) fn scaled_counters(&self, fields: &[FieldValue]) -> Vec<ProgressCounter> {
        fields
            .iter()
            .filter_map(|value| self.scaled_counter(&value.field))
            .cloned()
            .collect()
    }

    pub fn counters(&self) -> impl Iterator<Item = &ProgressCounter> {
        Self::counters_in(&self.addresses)
    }

    pub fn aligned_counters(&self) -> impl Iterator<Item = (&ProgressCounter, &ProgressCounter)> {
        Self::counters_in(&self.alternates)
            .filter(move |alternate| self.trusted.contains(&alternate.reference))
            .filter_map(move |alternate| {
                let own = self.counters().find(|own| own.field == alternate.field)?;
                Some((own, alternate))
            })
    }

    fn counters_in(addresses: &[ContentAddress]) -> impl Iterator<Item = &ProgressCounter> {
        addresses.iter().filter_map(|address| match address {
            ContentAddress::Counter(counter) => Some(counter),
            _ => None,
        })
    }
}

impl ContentAddress {
    pub fn root(&self) -> Option<std::borrow::Cow<'_, str>> {
        match self {
            Self::Reference { reference } => Some(reference.as_str().into()),
            Self::Counter(counter) => Some(counter.reference.as_str().into()),
            Self::Selection { selection } => trakkin_mappings_language::parse_selection(selection)
                .ok()
                .map(|s| std::borrow::Cow::Owned(s.root.into())),
        }
    }

    pub fn location(&self) -> &str {
        match self {
            Self::Reference { reference } => reference,
            Self::Selection { selection } => selection,
            Self::Counter(counter) => &counter.reference,
        }
    }

    /// Numbered coordinates from the outermost axis inward, such as season then episode.
    pub(crate) fn position(&self) -> Option<Vec<(String, String)>> {
        use trakkin_mappings_language::{Value, parse_selection};

        let Self::Selection { selection } = self else {
            return None;
        };
        let selector = parse_selection(selection).ok()?.selector?;
        let mut position = selector
            .predicates
            .iter()
            .filter_map(|(axis, predicate)| match &predicate.value {
                Value::Scalar(value) if value.starts_with(|c: char| c.is_ascii_digit()) => {
                    Some((axis.to_string(), value.clone()))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        position.sort_by_key(|(axis, _)| *axis == selector.target.to_string());
        (!position.is_empty()).then_some(position)
    }

    pub fn namespace(&self) -> Option<String> {
        let root = self.root()?;
        Some(root.split_once("://")?.0.to_owned())
    }

    pub fn reference(reference: impl Into<String>) -> Self {
        Self::Reference {
            reference: reference.into(),
        }
    }

    pub fn counter(
        reference: impl Into<String>,
        axis: impl Into<String>,
        field: impl Into<String>,
    ) -> Self {
        Self::Counter(ProgressCounter {
            reference: reference.into(),
            axis: axis.into(),
            field: field.into(),
            ticks_per_unit: NonZeroU32::MIN,
        })
    }
}

impl State {
    pub(crate) fn has_status(&self, status: Status) -> bool {
        self.value(&Field::Status) == Some(&Some(ItemValue::Status(status)))
    }

    pub(crate) fn completed_passes(&self) -> Option<u32> {
        match self.value(&Field::Completions)? {
            Some(ItemValue::Count(total)) if *total > 0 => Some(*total),
            _ => None,
        }
    }

    pub(crate) fn observation(&self, field: &Field) -> Option<&FieldValue> {
        self.fields.iter().find(|value| &value.field == field)
    }

    pub fn value(&self, field: &Field) -> Option<&Option<ItemValue>> {
        self.observation(field).map(|value| &value.value)
    }
}

impl FieldValue {
    pub(crate) fn tracking(tracked: bool) -> Self {
        Self {
            field: Field::Tracking,
            value: Some(ItemValue::Flag(tracked)),
            changed_at: None,
        }
    }
}

impl CapabilityProfile {
    pub(crate) fn field(&self, field: &Field) -> Option<&FieldProfile> {
        self.fields
            .iter()
            .find(|capability| capability.field == *field)
    }

    pub(crate) fn rating_scale(&self) -> Option<&RatingScale> {
        self.field(&Field::Rating)?.scale.as_ref()
    }

    pub(crate) fn can_write(&self, value: &FieldValue) -> bool {
        if matches!(
            value.field,
            Field::NamedFlag { .. } | Field::NamedCount { .. }
        ) {
            return false;
        }
        let Some(field) = self.field(&value.field) else {
            return false;
        };
        match (&value.field, &value.value) {
            (Field::Membership { .. }, Some(ItemValue::Flag(member))) => {
                field.list.as_ref().is_some_and(|list| {
                    if *member {
                        field.writable
                    } else {
                        list.removable
                    }
                })
            }
            (Field::Membership { .. }, _) => false,
            (Field::Note, Some(ItemValue::Text(text))) => {
                field.writable
                    && !text.is_empty()
                    && !text.contains('\0')
                    && field
                        .note_limit
                        .is_none_or(|limit| text.chars().count() <= limit as usize)
            }
            (Field::Note, Some(_)) => false,
            _ => field.writable && (value.value.is_some() || field.clearable),
        }
    }
}

impl Profile {
    pub(crate) fn capabilities_for(&self, item: &Item) -> Option<&CapabilityProfile> {
        self.capability_profiles
            .iter()
            .find(|profile| profile.id == item.capability_profile)
    }

    pub(crate) fn acquires(&self, namespace: &str) -> bool {
        self.lookup_namespaces.contains(namespace) && self.identity_namespaces.contains(namespace)
    }

    pub(crate) fn declares(&self, reference: &str) -> bool {
        reference
            .split_once("://")
            .is_some_and(|(namespace, _)| self.identity_namespaces.contains(namespace))
    }

    pub(crate) fn apply_to(&self, item: &mut Item) -> Option<&CapabilityProfile> {
        let (addresses, undeclared): (Vec<_>, Vec<_>) = std::mem::take(&mut item.addresses)
            .into_iter()
            .partition(|address| address.root().is_none_or(|root| self.declares(&root)));
        item.addresses = addresses;
        item.alternates
            .extend(undeclared.into_iter().map(|address| match address {
                ContentAddress::Counter(counter) => ContentAddress::reference(counter.reference),
                address => address,
            }));
        let capabilities = self.capabilities_for(item);
        item.rating_scale = capabilities
            .and_then(CapabilityProfile::rating_scale)
            .cloned();
        capabilities
    }

    pub(crate) fn semantic_profile(&self) -> String {
        let mut profile = self.clone();
        profile.capability_profiles.sort_by(|a, b| a.id.cmp(&b.id));
        for capabilities in &mut profile.capability_profiles {
            capabilities.fields.sort_by(|a, b| a.field.cmp(&b.field));
        }
        for effect in profile.write_effects.values_mut() {
            effect.description.clear();
        }
        profile.follow = None;
        profile.scan_interval_seconds = None;
        profile.callbacks = false;
        serde_json::to_string(&profile).expect("profile serializes")
    }

    pub(crate) fn fingerprint(&self) -> String {
        hex::encode(Sha256::digest(self.semantic_profile()))
    }
}

impl IdentifierPrecedence {
    pub fn rank<'a>(&self, alternates: &'a [ContentAddress]) -> Vec<&'a ContentAddress> {
        let mut ranked = alternates
            .iter()
            .map(|address| (address.namespace(), address))
            .filter(|(namespace, _)| {
                namespace
                    .as_ref()
                    .is_none_or(|ns| !self.ignored.contains(ns))
            })
            .collect::<Vec<_>>();
        ranked.sort_by_key(|(namespace, _)| {
            namespace
                .as_ref()
                .and_then(|ns| self.preferred.iter().position(|preferred| preferred == ns))
                .unwrap_or(self.preferred.len())
        });
        ranked.into_iter().map(|(_, address)| address).collect()
    }
}

impl RatingScale {
    pub(crate) fn convert(&self, value: &str, to: &Self) -> Option<String> {
        let scale = |s: &Self| trakkin_provider_sdk::library::RatingScale {
            minimum: s.minimum.clone(),
            minimum_exclusive: s.minimum_exclusive,
            maximum: s.maximum.clone(),
            step: s.step.clone(),
        };
        scale(self).convert(value, &scale(to))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json};

    use super::*;

    #[test]
    fn write_effect_descriptions_do_not_change_sync_semantics() {
        let mut profile = Profile::default();
        profile.write_effects.insert(
            Channel::Status,
            WriteEffect {
                affects: [Channel::Progress].into(),
                description: "updates progress".into(),
            },
        );
        let fingerprint = profile.fingerprint();
        profile
            .write_effects
            .get_mut(&Channel::Status)
            .unwrap()
            .description
            .clear();
        assert_eq!(fingerprint, profile.fingerprint());
        profile
            .write_effects
            .get_mut(&Channel::Status)
            .unwrap()
            .affects
            .insert(Channel::History);
        assert_ne!(fingerprint, profile.fingerprint());
    }

    #[test]
    fn missing_or_malformed_fields_cannot_become_clear_commands() {
        let field = json!({"kind": "rating"});
        assert!(from_value::<FieldValue>(json!({"field":field})).is_err());
        assert!(from_value::<FieldValue>(json!({"field":field,"value":{}})).is_err());
        assert!(
            from_value::<FieldValue>(json!({"field":field,"value":null}))
                .unwrap()
                .value
                .is_none()
        );
    }

    #[test]
    fn lookup_support_does_not_turn_an_external_identifier_into_an_alias() {
        let profile = Profile {
            lookup_namespaces: ["external".into()].into(),
            identity_namespaces: ["local".into()].into(),
            ..Default::default()
        };
        let mut item = Item {
            addresses: vec![
                ContentAddress::reference("local://1"),
                ContentAddress::counter("external://2", "episode", "episode"),
            ],
            alternates: vec![ContentAddress::reference("other://3")],
            ..Default::default()
        };
        profile.apply_to(&mut item);
        assert_eq!(item.references().collect::<Vec<_>>(), ["local://1"]);
        assert_eq!(
            item.alternates,
            [
                ContentAddress::reference("other://3"),
                ContentAddress::reference("external://2"),
            ]
        );
        let mut reordered = item.clone();
        reordered.alternates.reverse();
        assert!(!item.same_content(&reordered));
        assert_ne!(item.interpretation(), reordered.interpretation());
    }

    #[test]
    fn precedence_promotes_preferred_namespaces_and_drops_ignored_ones() {
        let alternates = [
            ContentAddress::reference("com.thetvdb://series/1"),
            ContentAddress::reference("org.themoviedb://tv/2"),
            ContentAddress::reference("com.imdb://title/tt0000003"),
            ContentAddress::Selection {
                selection: "org.themoviedb://tv/2 :: episode(season=1, episode=1)".into(),
            },
        ];
        let precedence = IdentifierPrecedence {
            preferred: vec!["org.themoviedb".into()],
            ignored: ["com.imdb".into()].into(),
        };
        assert_eq!(
            precedence.rank(&alternates),
            [&alternates[1], &alternates[3], &alternates[0]]
        );
        assert_eq!(
            IdentifierPrecedence::default().rank(&alternates),
            alternates.iter().collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_capability_profile_is_not_a_content_identifier() {
        let entry = Item {
            key: "a".into(),
            capability_profile: "provider-a/read-only".into(),
            addresses: vec![ContentAddress::reference("example.org://42")],
            ..Item::default()
        };
        let changed = Item {
            capability_profile: "writable".into(),
            ..entry.clone()
        };
        assert!(entry.same_content(&changed));
        assert!(!entry.same_interpretation(&changed));
        assert_ne!(entry.interpretation(), changed.interpretation());
    }
}
