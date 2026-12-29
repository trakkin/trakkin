use std::collections::{BTreeSet, HashSet};

use super::*;
use crate::{Namespace, NativeRef, codec::Wire, common::time};

pub(super) fn page_request(cursor: Option<&str>, limit: u32) -> Result<()> {
    if !(1..=MAXIMUM_PAGE_SIZE).contains(&limit) {
        return Err(Failure::invalid("invalid library page bounds"));
    }
    validate_cursor(cursor)
}

pub(super) fn validate_cursor(cursor: Option<&str>) -> Result<()> {
    if cursor.is_some_and(|cursor| cursor.is_empty() || cursor.len() > 16 * 1024) {
        return Err(Failure::invalid("invalid library page bounds"));
    }
    Ok(())
}

pub(super) fn keys(keys: &[String]) -> Result<()> {
    if !valid_batch(keys) || keys.iter().any(|key| !valid_key(key)) {
        return Err(Failure::invalid("invalid item key batch"));
    }
    Ok(())
}

pub(super) fn references(references: &[String]) -> Result<()> {
    if !valid_batch(references) || references.iter().any(|value| !NativeRef::is_valid(value)) {
        return Err(Failure::invalid("invalid reference batch"));
    }
    Ok(())
}

pub(super) fn profile(profile: &Profile) -> Result<()> {
    let mut ids = HashSet::new();
    if profile.maximum_writes > 0 && profile.mutation.is_none() {
        return Err(data("writable profiles require a mutation contract"));
    }
    if profile.maximum_writes > MAXIMUM_PAGE_SIZE
        || profile.capability_profiles.len() > MAXIMUM_PAGE_SIZE as usize
    {
        return Err(data("invalid provider limits"));
    }
    let mut operations = HashSet::new();
    let valid_channel = |value: i32| value != Channel::Unspecified as i32;
    for effect in &profile.write_effects {
        if !valid_channel(effect.write)
            || !operations.insert(effect.write)
            || effect.affects.iter().any(|value| !valid_channel(*value))
        {
            return Err(data("invalid or duplicate write effect"));
        }
    }
    for namespaces in [&profile.lookup_namespaces, &profile.identity_namespaces] {
        let mut seen = HashSet::new();
        if namespaces
            .iter()
            .any(|name| !Namespace::is_valid(name) || !seen.insert(name))
        {
            return Err(data("invalid or duplicate profile namespace"));
        }
    }
    if profile.write_events && profile.maximum_writes == 0 {
        return Err(data("event writes require a positive write limit"));
    }
    for capabilities in &profile.capability_profiles {
        if !valid_key(&capabilities.id) || !ids.insert(&capabilities.id) {
            return Err(data("invalid or duplicate capability profile ID"));
        }
        let mut fields = HashSet::new();
        for field in &capabilities.fields {
            let Some(key) = field.field.as_ref().and_then(|f| f.kind.as_ref()) else {
                return Err(data("missing field kind"));
            };
            if !fields.insert(key)
                || field.clearable && !field.writable
                || field.writable && profile.maximum_writes == 0
                || matches!(key,field::Kind::Progress(axis) if !valid_key(axis))
                || matches!(key, field::Kind::NamedFlag(name) | field::Kind::NamedCount(name) if field.writable || !NativeRef::is_valid(name))
            {
                return Err(data("invalid field capability"));
            }
            match (key, &field.list) {
                (field::Kind::Membership(id), Some(list))
                    if valid_key(id)
                        && valid_key(&list.label)
                        && list.semantic.as_deref().is_none_or(valid_key)
                        && !field.clearable
                        && (!list.removable || profile.maximum_writes > 0) => {}
                (field::Kind::Membership(_), _) | (_, Some(_)) => {
                    return Err(data("invalid list capability"));
                }
                _ => {}
            }
            if field
                .note_limit
                .is_some_and(|limit| limit == 0 || !matches!(key, field::Kind::Note(())))
            {
                return Err(data("invalid note limit"));
            }
            if matches!(key, field::Kind::Rating(())) != field.scale.is_some()
                || field.scale.as_ref().is_some_and(|s| !s.valid())
            {
                return Err(data("invalid rating scale"));
            }
        }
    }
    Ok(())
}

pub(super) fn item_page(page: &ItemPage, limit: u32, previous: Option<&str>) -> Result<()> {
    if page.items.len() > limit as usize
        || page.cursor.is_some() && (page.complete || page.cursor.as_deref() == previous)
    {
        return Err(data("invalid library page"));
    }
    validate_cursor(page.cursor.as_deref()).map_err(|_| data("invalid response cursor"))?;
    items(&page.items)
}

pub(super) fn item_results(keys: &[String], result: &Items) -> Result<()> {
    let mut keys: BTreeSet<_> = keys.iter().collect();
    for result in &result.items {
        if !keys.remove(&result.key) {
            return Err(data("unexpected item key"));
        }
        match &result.outcome {
            Some(item_result::Outcome::Found(value)) if value.key == result.key => item(value)?,
            Some(item_result::Outcome::Absent(())) => (),
            Some(item_result::Outcome::Unavailable(failure)) => {
                Failure::from_wire(failure.clone()).map_err(|_| data("invalid item failure"))?;
            }
            _ => return Err(data("invalid item outcome")),
        }
    }
    if !keys.is_empty() {
        return Err(data("missing item result"));
    }
    Ok(())
}

pub(super) fn matches(references: &[String], result: &Matches) -> Result<()> {
    let mut references: BTreeSet<_> = references.iter().collect();
    for result in &result.matches {
        if !references.remove(&result.reference) {
            return Err(data("unexpected lookup reference"));
        }
        if let Some(failure) = &result.failure {
            if !result.items.is_empty() {
                return Err(data("ambiguous lookup outcome"));
            }
            Failure::from_wire(failure.clone()).map_err(|_| data("invalid lookup failure"))?;
        }
        items(&result.items)?;
    }
    if !references.is_empty() {
        return Err(data("missing lookup result"));
    }
    Ok(())
}

pub(super) fn writes(writes: &[Write]) -> Result<Vec<String>> {
    let item_keys: Vec<_> = writes.iter().map(|write| write.item.clone()).collect();
    keys(&item_keys)?;
    let mut operations = HashSet::new();
    for write in writes {
        if write.operation_id.is_empty()
            || write.operation_id.len() > 128
            || !operations.insert(&write.operation_id)
            || match write.operation() {
                Operation::Update => write.fields.is_empty() || write.event.is_some(),
                Operation::Create => write.fields.is_empty() != write.event.is_some(),
                Operation::AppendEvent => !write.fields.is_empty() || write.event.is_none(),
                Operation::Remove => {
                    !write.fields.is_empty()
                        || write.event.is_some()
                        || write
                            .expected_revision
                            .as_ref()
                            .is_none_or(String::is_empty)
                }
                Operation::Unspecified => true,
            }
            || write.fields.len() > 50
        {
            return Err(Failure::invalid("invalid write size"));
        }
        if let Some(appended) = &write.event {
            event(appended).map_err(|_| Failure::invalid("invalid write event"))?;
            if appended.item.as_ref() != Some(&write.item)
                || !appended.id.as_ref().is_some_and(|id| valid_key(id))
            {
                return Err(Failure::invalid(
                    "write event needs an ID and the write item",
                ));
            }
        }
        let mut fields = HashSet::new();
        for value in &write.fields {
            let key = field_value(&value.field, &value.value, value.clear)
                .map_err(|_| Failure::invalid("invalid write field value"))?;
            if matches!(key, field::Kind::NamedFlag(_) | field::Kind::NamedCount(_)) {
                return Err(Failure::invalid("named fields have no write semantics"));
            }
            if !fields.insert(key) {
                return Err(Failure::invalid("duplicate write field"));
            }
        }
    }
    Ok(item_keys)
}

pub(super) fn write_results(keys: &[String], writes: &mut Writes) -> Result<()> {
    use write_result::Outcome;
    let mut pending: std::collections::BTreeMap<_, Option<WriteResult>> =
        keys.iter().map(|key| (key.as_str(), None)).collect();
    let mut seen = HashSet::new();
    for result in writes.results.drain(..) {
        let Some(slot) = pending.get_mut(result.item.as_str()) else {
            continue;
        };
        if !seen.insert(result.item.clone()) {
            *slot = None;
            continue;
        }
        let valid = match &result.outcome {
            Some(
                Outcome::Applied(value) | Outcome::Unchanged(value) | Outcome::Conflicted(value),
            ) => value.key == result.item && item(value).is_ok(),
            Some(Outcome::Rejected(failure) | Outcome::Uncertain(failure)) => {
                Failure::from_wire(failure.clone()).is_ok()
            }
            None => false,
        };
        if valid
            && result.native_event_id.as_deref().is_none_or(|id| {
                valid_key(id)
                    && matches!(
                        &result.outcome,
                        Some(Outcome::Applied(_) | Outcome::Uncertain(_))
                    )
            })
        {
            *slot = Some(result);
        }
    }
    if pending.values().all(Option::is_none) {
        return Err(data("no attributable write results"));
    }
    for key in keys {
        writes
            .results
            .push(pending.remove(key.as_str()).flatten().unwrap_or_else(|| {
                WriteResult::uncertain(key.clone(), data("missing or ambiguous write result"))
            }));
    }
    Ok(())
}

fn items(items: &[Item]) -> Result<()> {
    let mut keys = BTreeSet::new();
    for value in items {
        if !keys.insert(&value.key) {
            return Err(data("duplicate item key"));
        }
        item(value)?;
    }
    Ok(())
}

fn item(item: &Item) -> Result<()> {
    let mut counters = HashSet::new();
    let mut alternates = HashSet::new();
    if !valid_key(&item.key)
        || item
            .parent
            .as_ref()
            .is_some_and(|key| !valid_key(key) || key == &item.key)
        || !valid_key(&item.capability_profile)
        || item.addresses.len() > 64
        || item
            .addresses
            .iter()
            .any(|address| match &address.location {
                Some(content_address::Location::Counter(counter)) => {
                    !valid_counter(counter) || !counters.insert(&counter.field)
                }
                _ => !equivalent(address),
            })
        || item.alternates.len() > 64
        || item
            .alternates
            .iter()
            .any(|address| match &address.location {
                Some(content_address::Location::Counter(counter)) => {
                    !valid_counter(counter)
                        || !counters.contains(&counter.field)
                        || !alternates.insert((&counter.reference, &counter.field))
                }
                _ => !equivalent(address),
            })
    {
        return Err(data("invalid item identity"));
    }
    if let Some(artwork) = &item.artwork
        && [&artwork.portrait, &artwork.landscape, &artwork.square]
            .into_iter()
            .flatten()
            .any(|key| !valid_key(key))
    {
        return Err(data("invalid item artwork"));
    }
    if let Some(state) = &item.state {
        let mut fields = HashSet::new();
        for value in &state.fields {
            if value
                .changed_at
                .is_some_and(|time| time::timestamp_milliseconds(time).is_err())
            {
                return Err(data("invalid observation timestamp"));
            }
            if !fields.insert(field_value(
                &value.field,
                &value.value,
                value.confirmed_empty,
            )?) {
                return Err(data("duplicate item field"));
            }
        }
    }
    Ok(())
}

fn equivalent(address: &ContentAddress) -> bool {
    match &address.location {
        Some(content_address::Location::Reference(reference)) => NativeRef::is_valid(reference),
        Some(content_address::Location::Selection(selection)) => {
            !selection.trim().is_empty() && selection.len() <= 4096
        }
        _ => false,
    }
}

fn valid_counter(counter: &CounterAddress) -> bool {
    NativeRef::is_valid(&counter.reference)
        && valid_key(&counter.axis)
        && valid_key(&counter.field)
        && counter.ticks_per_unit > 0
}

fn field_value<'a>(
    field: &'a Option<Field>,
    value: &Option<Value>,
    empty: bool,
) -> Result<&'a field::Kind> {
    use field::Kind as Field;
    use value::Kind as Value;
    let field = field
        .as_ref()
        .and_then(|field| field.kind.as_ref())
        .ok_or_else(|| data("missing field"))?;
    let accepts: fn(&value::Kind) -> bool = match field {
        Field::NamedFlag(name) | Field::NamedCount(name) if !NativeRef::is_valid(name) => {
            return Err(data("invalid field reference"));
        }
        Field::Membership(id) if empty || !valid_key(id) => return Err(data("invalid membership")),
        Field::Note(()) => {
            |value| matches!(value, Value::Text(text) if !text.is_empty() && !text.contains('\0'))
        }
        Field::Membership(_) | Field::NamedFlag(_) | Field::Completed(()) => {
            |value| matches!(value, Value::Flag(_))
        }
        Field::NamedCount(_) | Field::Completions(()) => |value| matches!(value, Value::Count(_)),
        Field::Progress(axis) if !axis.is_empty() => |value| matches!(value, Value::Count(_)),
        Field::Progress(_) => return Err(data("empty progress axis")),
        Field::Status(()) => {
            |value| matches!(value, Value::Status(status) if *status != Status::Unspecified as i32)
        }
        Field::Rating(()) => {
            |value| matches!(value, Value::Rating(rating) if canonical_rating(rating).is_some())
        }
        Field::Started(()) | Field::Finished(()) => valid_moment,
    };
    if value.is_none() != empty
        || value
            .as_ref()
            .is_some_and(|value| !value.kind.as_ref().is_some_and(accepts))
    {
        return Err(data("field value does not match its type"));
    }
    Ok(field)
}

fn valid_moment(value: &value::Kind) -> bool {
    let value::Kind::Moment(moment) = value else {
        return false;
    };
    match moment.kind.as_ref() {
        Some(moment::Kind::Instant(value)) => time::timestamp_milliseconds(*value).is_ok(),
        Some(moment::Kind::Date(value)) => value.validate().is_ok(),
        None => false,
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 4096 && !key.chars().any(char::is_control)
}

fn valid_batch(values: &[String]) -> bool {
    !values.is_empty()
        && values.len() <= MAXIMUM_PAGE_SIZE as usize
        && values.iter().collect::<BTreeSet<_>>().len() == values.len()
}

fn data(message: &str) -> Failure {
    Failure::new(FailureKind::InvalidData, message)
}

pub(super) fn receipt_request(item: &str, native_id: &str) -> Result<()> {
    if !valid_key(item) || !valid_key(native_id) {
        return Err(Failure::invalid("invalid event receipt"));
    }
    Ok(())
}

pub(super) fn receipt(item: &str, native_id: &str, observed: &Event) -> Result<()> {
    event(observed)?;
    if observed.item.as_deref() != Some(item) || observed.id.as_deref() != Some(native_id) {
        return Err(data(
            "event receipt does not match the requested occurrence",
        ));
    }
    Ok(())
}

pub(super) fn event_page(page: &EventPage, previous: Option<&str>, limit: u32) -> Result<()> {
    validate_cursor(page.cursor.as_deref())?;
    validate_cursor(page.replay_cursor.as_deref())?;
    if page.events.len() + page.deleted_ids.len() > limit as usize
        || page.cursor.is_some()
            && (page.cursor.as_deref() == previous || page.replay_cursor.is_some())
    {
        return Err(data("invalid event pagination"));
    }
    let mut ids = HashSet::new();
    for id in &page.deleted_ids {
        if !valid_key(id) || !ids.insert(id) {
            return Err(data("invalid event deletion"));
        }
    }
    for observed in &page.events {
        event(observed)?;
        if !observed.id.as_ref().is_some_and(|id| ids.insert(id)) {
            return Err(data("history requires distinct occurrence IDs"));
        }
    }
    Ok(())
}

pub(super) fn event(event: &Event) -> Result<()> {
    if event.id.as_ref().is_some_and(|id| !valid_key(id))
        || event.item.as_ref().is_some_and(|item| !valid_key(item))
        || event.item.is_none() && event.references.is_empty()
        || event
            .references
            .iter()
            .any(|value| !NativeRef::is_valid(value))
        || event.kind == EventKind::Unspecified as i32
        || event
            .time
            .as_ref()
            .is_none_or(|moment| !valid_moment(&value::Kind::Moment(*moment)))
    {
        return Err(data("invalid history event"));
    }
    Ok(())
}

impl Signal {
    pub fn validate(&self) -> Result<()> {
        signal(self)
    }
}

pub(super) fn signal(signal: &Signal) -> Result<()> {
    signal
        .source
        .as_ref()
        .ok_or_else(|| data("missing signal source"))?
        .validate()?;
    validate_cursor(signal.cursor.as_deref())?;
    if signal.items.len() > MAXIMUM_PAGE_SIZE as usize
        || signal.items.iter().collect::<HashSet<_>>().len() != signal.items.len()
        || signal.events.len() > MAXIMUM_PAGE_SIZE as usize
        || signal.items.iter().any(|key| !valid_key(key))
    {
        return Err(data("invalid signal contents"));
    }
    signal.events.iter().try_for_each(event)
}

#[cfg(test)]
mod tests;
