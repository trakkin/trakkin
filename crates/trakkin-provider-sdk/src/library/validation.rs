use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::{
    CallbackHeader, CallbackRequest, CallbackResponse, CapabilityProfile, Channel, ContentAddress,
    Event, EventKind, EventPage, Failure, FailureKind, Field, FieldProfile, Item, ItemPage, Items,
    Key, MAX_CALLBACK_BODY_BYTES, MAX_PAGE_SIZE, Matches, Moment, Operation, Profile,
    ProgressCounter, Signal, Status, Value, Write, WriteResult, Writes, canonical_rating,
    content_address::Location, field, item_result, moment, value, write_result,
};
use crate::{
    Namespace, NativeRef, Timestamp,
    codec::Wire,
    common::{MAX_KEY_BYTES, ValidationError, key, require, time::timestamp_milliseconds, unique},
};

const MAX_ADDRESSES: usize = 64;
const MAX_CALLBACK_HEADERS: usize = 128;
const MAX_CURSOR_BYTES: usize = 16 * 1024;
const MAX_OPERATION_ID_BYTES: usize = 128;
const MAX_SELECTION_BYTES: usize = 4096;
const MAX_WRITE_FIELDS: usize = 50;

pub(super) fn profile(profile: &Profile) -> Result<(), ValidationError> {
    let writable = profile.maximum_writes > 0;
    if writable && profile.mutation.is_none() {
        return Err(ValidationError::Missing("description of how writes behave"));
    }
    require(
        profile.maximum_writes <= MAX_PAGE_SIZE && (writable || !profile.write_events),
        "limit of writes",
    )?;
    for effect in &profile.write_effects {
        let known = std::iter::once(&effect.write)
            .chain(&effect.affects)
            .all(|channel| *channel != Channel::Unspecified as i32);
        require(known, "write effect")?;
    }
    unique(
        profile.write_effects.iter().map(|effect| effect.write),
        "write effect",
    )?;
    for namespaces in [&profile.lookup_namespaces, &profile.identity_namespaces] {
        require(
            namespaces.iter().all(|name| Namespace::is_valid(name)),
            "namespace",
        )?;
        unique(namespaces, "namespace")?;
    }
    require(
        profile.capability_profiles.len() <= MAX_PAGE_SIZE as usize,
        "number of capability profiles",
    )?;
    unique(
        profile
            .capability_profiles
            .iter()
            .map(|profile| &profile.id),
        "ID of a capability profile",
    )?;
    profile
        .capability_profiles
        .iter()
        .try_for_each(|profile| capability_profile(profile, writable))
}

pub(super) fn page_request(cursor: Option<&str>, limit: u32) -> Result<(), ValidationError> {
    require((1..=MAX_PAGE_SIZE).contains(&limit), "page size")?;
    self::cursor(cursor)
}

pub(super) fn item_page(
    page: &ItemPage,
    limit: u32,
    previous: Option<&str>,
) -> Result<(), ValidationError> {
    require(page.items.len() <= limit as usize, "number of items")?;
    next_cursor(page.cursor.as_deref(), previous)?;
    if page.complete && page.cursor.is_some() {
        return Err(ValidationError::Unexpected("cursor after the last page"));
    }
    items(&page.items)
}

pub(super) fn keys(keys: &[String]) -> Result<(), ValidationError> {
    require(
        is_valid_batch(keys) && keys.iter().all(|key| is_valid_key(key)),
        "list of item keys",
    )
}

pub(super) fn item_results(items: &Items, keys: &[String]) -> Result<(), ValidationError> {
    let mut missing: BTreeSet<_> = keys.iter().collect();
    for result in &items.items {
        if !missing.remove(&result.key) {
            return Err(ValidationError::Unexpected("result for an item"));
        }
        match &result.outcome {
            Some(item_result::Outcome::Found(found)) => {
                require(found.key == result.key, "key of an item")?;
                item(found)?;
            }
            Some(item_result::Outcome::Absent(())) => {}
            Some(item_result::Outcome::Unavailable(failure)) => {
                Failure::from_wire(failure.clone())?;
            }
            None => return Err(ValidationError::Missing("result for an item")),
        }
    }
    if !missing.is_empty() {
        return Err(ValidationError::Missing("result for an item"));
    }
    Ok(())
}

pub(super) fn references(references: &[String]) -> Result<(), ValidationError> {
    require(
        is_valid_batch(references) && references.iter().all(|value| NativeRef::is_valid(value)),
        "list of references",
    )
}

pub(super) fn matches(matches: &Matches, references: &[String]) -> Result<(), ValidationError> {
    let mut missing: BTreeSet<_> = references.iter().collect();
    for found in &matches.matches {
        if !missing.remove(&found.reference) {
            return Err(ValidationError::Unexpected("match of a reference"));
        }
        if let Some(failure) = &found.failure {
            require(found.items.is_empty(), "match of a reference")?;
            Failure::from_wire(failure.clone())?;
        }
        items(&found.items)?;
    }
    if !missing.is_empty() {
        return Err(ValidationError::Missing("match of a reference"));
    }
    Ok(())
}

pub(super) fn event_page_request(
    cursor: Option<&str>,
    limit: u32,
    since: Option<Timestamp>,
    replay_cursor: Option<&str>,
) -> Result<(), ValidationError> {
    page_request(cursor, limit)?;
    since.map(timestamp_milliseconds).transpose()?;
    self::cursor(replay_cursor)
}

pub(super) fn event_page(
    page: &EventPage,
    limit: u32,
    previous: Option<&str>,
) -> Result<(), ValidationError> {
    require(
        page.events.len() + page.deleted_ids.len() <= limit as usize,
        "number of events",
    )?;
    next_cursor(page.cursor.as_deref(), previous)?;
    cursor(page.replay_cursor.as_deref())?;
    if page.cursor.is_some() && page.replay_cursor.is_some() {
        return Err(ValidationError::Unexpected(
            "replay cursor before the last page",
        ));
    }
    let mut ids: Vec<_> = page.deleted_ids.iter().collect();
    for observed in &page.events {
        event(observed)?;
        ids.push(
            observed
                .id
                .as_ref()
                .ok_or(ValidationError::Missing("ID of an event"))?,
        );
    }
    require(ids.iter().all(|id| is_valid_key(id)), "ID of an event")?;
    unique(ids, "ID of an event")
}

pub(super) fn event_request(item: &str, native_id: &str) -> Result<(), ValidationError> {
    require(is_valid_key(item), "item of an event")?;
    require(is_valid_key(native_id), "ID of an event")
}

pub(super) fn requested_event(
    event: &Event,
    item: &str,
    native_id: &str,
) -> Result<(), ValidationError> {
    self::event(event)?;
    if event.item.as_deref() != Some(item) || event.id.as_deref() != Some(native_id) {
        return Err(ValidationError::Unexpected("event"));
    }
    Ok(())
}

/// Returns the items to change, for the check of the results.
pub(super) fn writes(writes: &[Write]) -> Result<Vec<String>, ValidationError> {
    let item_keys: Vec<_> = writes.iter().map(|write| write.item.clone()).collect();
    keys(&item_keys)?;
    unique(
        writes.iter().map(|write| &write.operation_id),
        "operation ID of a write",
    )?;
    writes.iter().try_for_each(write)?;
    Ok(item_keys)
}

/// Returns one result for each item, and an uncertain one where the provider's answer isn't clear.
pub(super) fn write_results(writes: Writes, keys: Vec<String>) -> Result<Writes, ValidationError> {
    let mut clear: BTreeMap<_, Vec<WriteResult>> = BTreeMap::new();
    for result in writes.results {
        clear.entry(result.item.clone()).or_default().push(result);
    }
    let mut attributed = false;
    let results = keys
        .into_iter()
        .map(|key| match clear.remove(&key).as_deref_mut() {
            Some([result]) if is_valid_result(result) => {
                attributed = true;
                std::mem::take(result)
            }
            _ => WriteResult::uncertain(
                key,
                Failure::new(
                    FailureKind::InvalidData,
                    "The provider didn't say whether it saved the change.",
                ),
            ),
        })
        .collect();
    if !attributed {
        return Err(ValidationError::Missing("result of a write"));
    }
    Ok(Writes { results })
}

pub(super) fn cursor(cursor: Option<&str>) -> Result<(), ValidationError> {
    require(
        cursor.is_none_or(|cursor| (1..=MAX_CURSOR_BYTES).contains(&cursor.len())),
        "cursor",
    )
}

pub(super) fn signal(signal: &Signal) -> Result<(), ValidationError> {
    key(signal.library.as_ref(), "library of a signal")?;
    cursor(signal.cursor.as_deref())?;
    require(
        signal.items.len() <= MAX_PAGE_SIZE as usize
            && signal.items.iter().all(|key| is_valid_key(key)),
        "list of item keys",
    )?;
    unique(&signal.items, "key of an item")?;
    require(
        signal.events.len() <= MAX_PAGE_SIZE as usize,
        "number of events",
    )?;
    signal.events.iter().try_for_each(event)
}

pub(super) fn followed_signal(
    signal: &Signal,
    library: Option<&Key>,
) -> Result<(), ValidationError> {
    if signal.library.as_ref() != library {
        return Err(ValidationError::Unexpected("library of a signal"));
    }
    self::signal(signal)
}

pub(super) fn callback_request(request: &CallbackRequest) -> Result<(), ValidationError> {
    callback_content(&request.headers, &request.body)
}

pub(super) fn callback_response(response: &CallbackResponse) -> Result<(), ValidationError> {
    require(
        (200..=599).contains(&response.status),
        "status of a callback",
    )?;
    callback_content(&response.headers, &response.body)?;
    require(
        response.signals.len() <= MAX_PAGE_SIZE as usize,
        "number of signals",
    )?;
    response.signals.iter().try_for_each(signal)
}

fn capability_profile(profile: &CapabilityProfile, writable: bool) -> Result<(), ValidationError> {
    require(is_valid_key(&profile.id), "ID of a capability profile")?;
    for field in &profile.fields {
        field_profile(field, writable)?;
    }
    unique(
        profile.fields.iter().map(|field| &field.field),
        "field of a capability profile",
    )
}

fn field_profile(profile: &FieldProfile, writable: bool) -> Result<(), ValidationError> {
    use field::Kind;

    let kind = field_kind(&profile.field)?;
    let named = matches!(kind, Kind::NamedFlag(_) | Kind::NamedCount(_));
    require(
        (writable && !named || !profile.writable) && (profile.writable || !profile.clearable),
        "field of a capability profile",
    )?;
    let valid_list = match (kind, &profile.list) {
        (Kind::Membership(_), Some(list)) => {
            is_valid_key(&list.label)
                && list.semantic.as_deref().is_none_or(is_valid_key)
                && !profile.clearable
                && (writable || !list.removable)
        }
        (Kind::Membership(_), None) => false,
        (_, list) => list.is_none(),
    };
    require(valid_list, "list of a field")?;
    require(
        profile
            .note_limit
            .is_none_or(|limit| limit > 0 && matches!(kind, Kind::Note(()))),
        "note limit",
    )?;
    let valid_scale = match (kind, &profile.scale) {
        (Kind::Rating(()), Some(scale)) => scale.is_valid(),
        (Kind::Rating(()), None) => false,
        (_, scale) => scale.is_none(),
    };
    require(valid_scale, "rating scale")
}

fn next_cursor(cursor: Option<&str>, previous: Option<&str>) -> Result<(), ValidationError> {
    self::cursor(cursor)?;
    require(cursor.is_none() || cursor != previous, "next cursor")
}

fn items(items: &[Item]) -> Result<(), ValidationError> {
    unique(items.iter().map(|item| &item.key), "key of an item")?;
    items.iter().try_for_each(item)
}

fn item(item: &Item) -> Result<(), ValidationError> {
    require(is_valid_key(&item.key), "key of an item")?;
    require(
        item.parent
            .as_ref()
            .is_none_or(|parent| is_valid_key(parent) && parent != &item.key),
        "parent of an item",
    )?;
    require(
        is_valid_key(&item.capability_profile),
        "capability profile of an item",
    )?;
    let mut counters = HashSet::new();
    let mut alternates = HashSet::new();
    require(
        are_valid_addresses(&item.addresses, |counter| counters.insert(&counter.field))
            && are_valid_addresses(&item.alternates, |counter| {
                counters.contains(&counter.field)
                    && alternates.insert((&counter.reference, &counter.field))
            }),
        "address of an item",
    )?;
    if let Some(artwork) = &item.artwork {
        let keys = [&artwork.portrait, &artwork.landscape, &artwork.square];
        require(
            keys.into_iter().flatten().all(|key| is_valid_key(key)),
            "artwork of an item",
        )?;
    }
    if let Some(state) = &item.state {
        let mut fields = HashSet::new();
        for value in &state.fields {
            value.changed_at.map(timestamp_milliseconds).transpose()?;
            let field = field_value(&value.field, &value.value, value.confirmed_empty)?;
            if !fields.insert(field) {
                return Err(ValidationError::Duplicate("field of an item"));
            }
        }
    }
    Ok(())
}

fn event(event: &Event) -> Result<(), ValidationError> {
    require(
        event.id.as_deref().is_none_or(is_valid_key),
        "ID of an event",
    )?;
    require(
        event.item.as_deref().is_none_or(is_valid_key)
            && (event.item.is_some() || !event.references.is_empty()),
        "item of an event",
    )?;
    require(
        event
            .references
            .iter()
            .all(|value| NativeRef::is_valid(value)),
        "reference of an event",
    )?;
    require(
        event.kind != EventKind::Unspecified as i32,
        "kind of an event",
    )?;
    require(
        event.time.as_ref().is_some_and(is_valid_moment),
        "time of an event",
    )
}

fn write(write: &Write) -> Result<(), ValidationError> {
    require(
        (1..=MAX_OPERATION_ID_BYTES).contains(&write.operation_id.len()),
        "operation ID of a write",
    )?;
    let revision = write.expected_revision.as_deref().unwrap_or_default();
    let (has_fields, has_event) = (!write.fields.is_empty(), write.event.is_some());
    let valid = match write.operation() {
        Operation::Update => has_fields && !has_event,
        Operation::Create => has_fields != has_event,
        Operation::AppendEvent => !has_fields && has_event,
        Operation::Remove => !has_fields && !has_event && !revision.is_empty(),
        Operation::Unspecified => false,
    };
    require(valid && write.fields.len() <= MAX_WRITE_FIELDS, "write")?;
    if let Some(appended) = &write.event {
        event(appended)?;
        require(
            appended.id.is_some() && appended.item.as_ref() == Some(&write.item),
            "event of a write",
        )?;
    }
    let mut fields = HashSet::new();
    for value in &write.fields {
        let field = field_value(&value.field, &value.value, value.clear)?;
        require(
            !matches!(
                field,
                field::Kind::NamedFlag(_) | field::Kind::NamedCount(_)
            ),
            "field of a write",
        )?;
        if !fields.insert(field) {
            return Err(ValidationError::Duplicate("field of a write"));
        }
    }
    Ok(())
}

fn is_valid_result(result: &WriteResult) -> bool {
    use write_result::Outcome;

    let valid = match &result.outcome {
        Some(Outcome::Applied(found) | Outcome::Unchanged(found) | Outcome::Conflicted(found)) => {
            found.key == result.item && item(found).is_ok()
        }
        Some(Outcome::Rejected(failure) | Outcome::Uncertain(failure)) => {
            Failure::from_wire(failure.clone()).is_ok()
        }
        None => false,
    };
    let may_have_event = matches!(
        &result.outcome,
        Some(Outcome::Applied(_) | Outcome::Uncertain(_))
    );
    valid
        && result
            .native_event_id
            .as_deref()
            .is_none_or(|id| may_have_event && is_valid_key(id))
}

fn field_kind(field: &Option<Field>) -> Result<&field::Kind, ValidationError> {
    use field::Kind;

    let kind = field
        .as_ref()
        .and_then(|field| field.kind.as_ref())
        .ok_or(ValidationError::Missing("kind of a field"))?;
    let valid = match kind {
        Kind::Progress(axis) => is_valid_key(axis),
        Kind::Membership(list) => is_valid_key(list),
        Kind::NamedFlag(name) | Kind::NamedCount(name) => NativeRef::is_valid(name),
        _ => true,
    };
    require(valid, "kind of a field")?;
    Ok(kind)
}

fn field_value<'a>(
    field: &'a Option<Field>,
    value: &Option<Value>,
    empty: bool,
) -> Result<&'a field::Kind, ValidationError> {
    let field = field_kind(field)?;
    let valid = match value {
        Some(value) => {
            !empty
                && value
                    .kind
                    .as_ref()
                    .is_some_and(|value| is_valid_value(field, value))
        }
        None => empty && !matches!(field, field::Kind::Membership(_)),
    };
    require(valid, "value of a field")?;
    Ok(field)
}

fn is_valid_value(field: &field::Kind, value: &value::Kind) -> bool {
    use field::Kind as Field;
    use value::Kind as Value;

    match (field, value) {
        (Field::Completed(()) | Field::NamedFlag(_) | Field::Membership(_), Value::Flag(_))
        | (Field::Completions(()) | Field::Progress(_) | Field::NamedCount(_), Value::Count(_)) => {
            true
        }
        (Field::Status(()), Value::Status(status)) => *status != Status::Unspecified as i32,
        (Field::Rating(()), Value::Rating(rating)) => canonical_rating(rating).is_some(),
        (Field::Started(()) | Field::Finished(()), Value::Moment(moment)) => {
            is_valid_moment(moment)
        }
        (Field::Note(()), Value::Text(text)) => !text.is_empty() && !text.contains('\0'),
        _ => false,
    }
}

fn is_valid_moment(moment: &Moment) -> bool {
    match &moment.kind {
        Some(moment::Kind::Instant(time)) => timestamp_milliseconds(*time).is_ok(),
        Some(moment::Kind::Date(date)) => date.validate().is_ok(),
        None => false,
    }
}

fn are_valid_addresses<'a>(
    addresses: &'a [ContentAddress],
    mut accepts: impl FnMut(&'a ProgressCounter) -> bool,
) -> bool {
    addresses.len() <= MAX_ADDRESSES
        && addresses.iter().all(|address| match &address.location {
            Some(Location::Reference(reference)) => NativeRef::is_valid(reference),
            Some(Location::Selection(selection)) => {
                !selection.trim().is_empty() && selection.len() <= MAX_SELECTION_BYTES
            }
            Some(Location::Counter(counter)) => {
                NativeRef::is_valid(&counter.reference)
                    && is_valid_key(&counter.axis)
                    && is_valid_key(&counter.field)
                    && counter.ticks_per_unit > 0
                    && accepts(counter)
            }
            None => false,
        })
}

fn is_valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= MAX_KEY_BYTES && !key.chars().any(char::is_control)
}

fn is_valid_batch(values: &[String]) -> bool {
    (1..=MAX_PAGE_SIZE as usize).contains(&values.len())
        && values.iter().collect::<BTreeSet<_>>().len() == values.len()
}

fn callback_content(headers: &[CallbackHeader], body: &[u8]) -> Result<(), ValidationError> {
    require(
        headers.len() <= MAX_CALLBACK_HEADERS,
        "number of callback headers",
    )?;
    require(body.len() <= MAX_CALLBACK_BODY_BYTES, "size of a callback")
}

#[cfg(test)]
mod tests;
