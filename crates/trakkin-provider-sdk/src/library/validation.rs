use std::collections::{BTreeSet, HashSet};

use super::*;
use crate::{NativeRef, codec::Wire};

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

pub(super) fn item_page(page: &ItemPage, limit: u32, previous: Option<&str>) -> Result<()> {
    if page.items.len() > limit as usize
        || page.cursor.is_some() && page.cursor.as_deref() == previous
    {
        return Err(data("invalid library page"));
    }
    validate_cursor(page.cursor.as_deref()).map_err(|_| data("invalid response cursor"))?;
    items(&page.items)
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
    for write in writes {
        if write.fields.is_empty() || write.fields.len() > 50 {
            return Err(Failure::invalid("invalid write size"));
        }
        let mut fields = HashSet::new();
        for value in &write.fields {
            let key = field_value(&value.field, &value.value)
                .map_err(|_| Failure::invalid("invalid write field value"))?;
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
        if valid {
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
    if !valid_key(&item.key)
        || item
            .parent
            .as_ref()
            .is_some_and(|key| !valid_key(key) || key == &item.key)
        || item.addresses.len() > 64
        || !item.addresses.iter().all(valid_address)
    {
        return Err(data("invalid item identity"));
    }
    if let Some(state) = &item.state {
        let mut fields = HashSet::new();
        for value in &state.fields {
            if !fields.insert(field_value(&value.field, &value.value)?) {
                return Err(data("duplicate item field"));
            }
        }
    }
    Ok(())
}

fn valid_address(address: &ContentAddress) -> bool {
    match &address.location {
        Some(content_address::Location::Reference(reference)) => NativeRef::is_valid(reference),
        Some(content_address::Location::Selection(selection)) => {
            !selection.trim().is_empty() && selection.len() <= 4096
        }
        Some(content_address::Location::Counter(counter)) => {
            NativeRef::is_valid(&counter.reference) && valid_key(&counter.axis)
        }
        None => false,
    }
}

fn field_value<'a>(field: &'a Option<Field>, value: &Option<Value>) -> Result<&'a field::Kind> {
    use field::Kind as Field;
    use value::Kind as Value;
    let field = field
        .as_ref()
        .and_then(|field| field.kind.as_ref())
        .ok_or_else(|| data("missing field"))?;
    let accepts: fn(&value::Kind) -> bool = match field {
        Field::Completed(()) => |value| matches!(value, Value::Flag(_)),
        Field::Progress(axis) if !axis.is_empty() => |value| matches!(value, Value::Count(_)),
        Field::Progress(_) => return Err(data("empty progress axis")),
    };
    if !value
        .as_ref()
        .and_then(|value| value.kind.as_ref())
        .is_some_and(accepts)
    {
        return Err(data("field value does not match its type"));
    }
    Ok(field)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn book(key: &str) -> Item {
        Item {
            key: key.into(),
            title: "Book".into(),
            ..Default::default()
        }
    }

    #[test]
    fn addresses_are_independent_of_identifier_schemas() {
        let mut entry = book("1");
        entry.addresses = vec![
            ContentAddress::reference("local.archive://Ω:004a/10.5"),
            ContentAddress::counter("local.archive://Ω:004a/10.5", "leaf"),
            ContentAddress::selection("partner://series :: episode(episode=1)"),
        ];
        item(&entry).unwrap();
        entry.addresses.push(ContentAddress::reference("invalid"));
        assert!(item(&entry).is_err());
    }

    #[test]
    fn ambiguous_writes_do_not_discard_other_confirmations() {
        let keys = vec!["a".into(), "b".into(), "c".into(), "d".into()];
        let mut wrong = WriteResult::applied(book("other"));
        wrong.item = "d".into();
        let mut response = Writes {
            results: vec![
                WriteResult::applied(book("b")),
                WriteResult::applied(book("a")),
                WriteResult::applied(book("b")),
                wrong,
                WriteResult::applied(book("extra")),
            ],
        };
        write_results(&keys, &mut response).unwrap();
        assert_eq!(response.results.len(), 4);
        assert_eq!(response.results[0], WriteResult::applied(book("a")));
        assert!(
            response.results[1..]
                .iter()
                .all(|r| matches!(r.outcome, Some(write_result::Outcome::Uncertain(_))))
        );
    }
}
