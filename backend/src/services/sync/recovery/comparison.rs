use std::collections::BTreeSet;

use rust_decimal::Decimal;
use uuid::Uuid;

use super::Comparison;
use crate::{
    models::{
        catalog::{ContentAddress, Field, FieldValue, Item, ItemValue, Profile, State},
        sync::{Operation, ProposedWrite, WriteEffects, WriteOrigin, routes, same_values},
    },
    services::sync::{FindingKind, engine::validate_fields, planner},
    storage::{catalog::Version, sync::UndoWrite},
};

impl Comparison<'_> {
    pub(super) fn undo_item(&mut self, profile: &Profile, write: &UndoWrite, versions: &[Version]) {
        let dest = write.document.destination;
        let Some(index) = versions
            .iter()
            .position(|v| Some(v.valid_from) == write.before_revision)
        else {
            self.findings.note(
                FindingKind::Safeguard,
                Some(dest),
                format!(
                    "{} \u{00b7} The earlier version expired.",
                    write.document.title
                ),
            );
            return;
        };
        let versions = &versions[index..];
        let prior = &versions[0];
        let remaining = &versions[1..];
        let Some(result) = remaining
            .first()
            .filter(|v| Some(v.valid_from) == write.after_revision && v.write_id == Some(write.id))
        else {
            self.findings.item(
                FindingKind::Conflict,
                dest,
                &prior.document,
                Some("The provider result could not be attributed to this change.".into()),
            );
            return;
        };
        let live = remaining.last().expect("the confirmed version is present");
        // Later changes by Trakkin itself don't matter once they have been undone as well.
        let later = if remaining.iter().all(|v| v.write_id.is_some()) {
            std::slice::from_ref(live)
        } else {
            remaining
        };
        if live.valid_until.is_some()
            || versions
                .windows(2)
                .any(|pair| pair[0].valid_until != Some(pair[1].valid_from))
            || later.iter().any(|v| {
                v.retired
                    || !same_identity(&result.document, &v.document)
                    || tracked(&result.document) != tracked(&v.document)
                    || (write.document.operation == Operation::Create
                        && !same_fields(&result.document, &v.document))
            })
        {
            self.findings.item(
                FindingKind::Conflict,
                dest,
                &prior.document,
                Some(
                    "Later changes are protected. Restore an item version to replace them.".into(),
                ),
            );
            return;
        }
        // A play that completed an item is undone by restoring the item, not by editing its history.
        let watched = FieldValue {
            field: Field::Completed,
            value: Some(ItemValue::Flag(true)),
            changed_at: None,
        };
        let requested = if write.document.events.is_empty() {
            write.document.fields.as_slice()
        } else {
            std::slice::from_ref(&watched)
        };
        let mut selected = BTreeSet::new();
        if write.document.operation == Operation::Create {
            selected.extend(requested.iter().map(|value| value.field.clone()));
        } else if write.document.operation != Operation::Remove {
            for value in requested {
                let state = |v: &Version| {
                    v.document
                        .state
                        .as_ref()
                        .and_then(|s| s.fields.iter().find(|f| f.field == value.field))
                        .cloned()
                };
                let post = state(result);
                if post.as_ref().is_some_and(|v| v.value == value.value)
                    && state(prior).is_some_and(|v| v.value != value.value)
                    && later.iter().all(|v| state(v) == post)
                {
                    selected.insert(value.field.clone());
                } else {
                    self.findings.item(
                        FindingKind::Conflict,
                        dest,
                        &prior.document,
                        Some(format!(
                            "{} was already restored, changed later or lacks a confirmed prior value.",
                            planner::field_name(&value.field)
                        )),
                    );
                }
            }
            if selected.is_empty() {
                return;
            }
        }
        self.compare(
            dest,
            profile,
            &prior.document,
            live,
            (!selected.is_empty()).then_some(&selected),
        );
    }

    /// Proposes removing a title that first appeared after `start` and hasn't changed since.
    pub(super) fn remove_added(
        &mut self,
        profile: &Profile,
        source: Uuid,
        start: i64,
        versions: &[Version],
    ) -> bool {
        let is_tracked = |v: &&Version| tracked(&v.document) == Some(true);
        if versions
            .iter()
            .any(|v| v.valid_from <= start && is_tracked(&v))
        {
            return false;
        }
        let (Some(added), Some(live)) = (versions.iter().find(is_tracked), versions.last()) else {
            return false;
        };
        // Services move a title between lists by themselves as its episodes change.
        let own_fields = |item: &Item| {
            let mut item = item.clone();
            if let Some(state) = &mut item.state {
                state.fields.retain(|value| value.field != Field::Status);
            }
            item
        };
        if !same_fields(&own_fields(&added.document), &own_fields(&live.document))
            || !profile
                .capabilities_for(&live.document)
                .is_some_and(|capabilities| capabilities.removable)
        {
            return false;
        }
        let mut absent = live.document.clone();
        absent.state = Some(State::default());
        let proposed = self.writes.len();
        self.compare(source, profile, &absent, live, None);
        self.writes.len() > proposed
    }

    pub(super) fn compare(
        &mut self,
        source: Uuid,
        profile: &Profile,
        saved: &Item,
        current: &Version,
        selected: Option<&BTreeSet<Field>>,
    ) {
        use FindingKind::*;
        self.compared += 1;
        let live = &current.document;
        let mut skip =
            |kind, reason: &str| self.findings.item(kind, source, saved, Some(reason.into()));
        if current.retired || !same_identity(saved, live) {
            return skip(
                Conflict,
                "The provider cannot confirm the original item identity. No change proposed.",
            );
        }
        let (Some(previous), Some(now), Some(capabilities)) =
            (&saved.state, &live.state, profile.capabilities_for(live))
        else {
            return skip(
                UnsupportedField,
                "The saved or current user state is unavailable.",
            );
        };
        if profile.maximum_writes == 0 {
            return skip(UnsupportedDirection, "This library is read-only.");
        }
        let operation = match (previous.tracked, now.tracked) {
            (false, false) => {
                self.unchanged += 1;
                return;
            }
            (false, true) if !capabilities.removable => {
                // An episode leaves the library with its show, but its own values can be restored.
                if previous.fields.is_empty() {
                    return skip(
                        UnsupportedDirection,
                        "The provider can't remove this entry.",
                    );
                }
                Operation::Update
            }
            (false, true) if !self.request.include_removals => {
                return skip(
                    Safeguard,
                    "Left an added entry in place. Select entry removals to review it separately.",
                );
            }
            (false, true)
                if !profile.mutation.as_ref().is_some_and(|m| m.checks_revision)
                    || now.revision.is_none() =>
            {
                return skip(
                    UnsupportedDirection,
                    "The provider cannot verify removal of this entry.",
                );
            }
            (false, true) => Operation::Remove,
            (true, false)
                if !capabilities.creatable
                    || saved.capability_profile != live.capability_profile =>
            {
                return skip(
                    UnsupportedDirection,
                    "The current provider cannot safely recreate this entry with its original permissions.",
                );
            }
            (true, false) => Operation::Create,
            (true, true) => Operation::Update,
        };
        let mut fields = vec![];
        let mut unsupported = false;
        if operation != Operation::Remove {
            for value in &previous.fields {
                if selected.is_some_and(|set| !set.contains(&value.field)) {
                    continue;
                }
                let Some(candidate) = convert(saved, live, value) else {
                    unsupported = true;
                    skip(
                        UnsupportedField,
                        &format!(
                            "{} has no exact conversion in the current provider.",
                            planner::field_name(&value.field)
                        ),
                    );
                    continue;
                };
                let existing = now.value(&candidate.field);
                if (operation == Operation::Update && existing == Some(&candidate.value))
                    || (operation == Operation::Create && candidate.value.is_none())
                {
                    continue;
                }
                if !capabilities.can_write(&candidate)
                    || (existing.is_none() && operation == Operation::Update)
                    || routes::channel(&candidate.field).is_none()
                {
                    unsupported = true;
                    skip(
                        UnsupportedField,
                        &format!(
                            "{} is unavailable or read-only.",
                            planner::field_name(&candidate.field)
                        ),
                    );
                    continue;
                }
                fields.push(candidate);
            }
            if fields.is_empty() {
                if operation == Operation::Create {
                    skip(
                        UnsupportedField,
                        "There are no supported values with which to recreate this entry.",
                    )
                } else if !unsupported {
                    self.unchanged += 1;
                }
                return;
            }
            if fields.len() > 50 || validate_fields(live, &fields).is_err() {
                return skip(
                    Safeguard,
                    "Saved fields are incompatible with the current provider limits or dates.",
                );
            }
        }
        let effects =
            WriteEffects::for_fields(Some(profile), &fields, operation == Operation::Create);
        let before = if operation == Operation::Remove {
            now.fields.clone()
        } else {
            effects.before(live, &fields)
        };
        let proposal = ProposedWrite {
            mutation: profile.mutation.clone(),
            interpretation: live.interpretation(),
            derived_status: false,
            references: live.identity_roots(),
            destination: source,
            item_key: live.key.clone(),
            title: live.title.clone(),
            progress_counters: live.scaled_counters(&fields),
            fields,
            events: vec![],
            contributors: BTreeSet::new(),
            before,
            removal_source: None,
            guard_revision: Some(current.valid_from),
            operation,
            origin: WriteOrigin::Recovery,
            effects,
            locks: vec![],
        };
        if self
            .locks
            .get(&(source, live.key.clone()))
            .is_some_and(|locks| proposal.blocked(locks))
        {
            return skip(
                Locked,
                "This entry or a related field is protected by an existing lock.",
            );
        }
        self.writes.push(proposal);
    }
}

fn tracked(item: &Item) -> Option<bool> {
    item.state.as_ref().map(|s| s.tracked)
}

fn same_fields(a: &Item, b: &Item) -> bool {
    match (&a.state, &b.state) {
        (Some(a), Some(b)) => same_values(&a.fields, &b.fields),
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// A provider can add identifiers over time. Replacing or dropping one could mean another item.
fn same_identity(saved: &Item, current: &Item) -> bool {
    fn references(item: &Item) -> BTreeSet<&ContentAddress> {
        item.addresses
            .iter()
            .filter(|a| {
                matches!(
                    a,
                    ContentAddress::Reference { .. } | ContentAddress::Selection { .. }
                )
            })
            .collect()
    }

    if saved.key != current.key {
        return false;
    }
    let original = references(saved);
    if original.is_empty() {
        return saved
            .addresses
            .iter()
            .any(|a| matches!(a, ContentAddress::Counter(_)))
            && saved.same_content(current);
    }
    original.is_subset(&references(current))
}

fn convert(saved: &Item, live: &Item, value: &FieldValue) -> Option<FieldValue> {
    let mut next = value.clone();
    next.changed_at = None;
    match (&next.field, &mut next.value) {
        (Field::Rating, Some(ItemValue::Rating(score))) => {
            let from = saved.rating_scale.as_ref()?;
            let to = live.rating_scale.as_ref()?;
            let converted = from.convert(score, to)?;
            let decimal = |v: &str| v.parse::<Decimal>().ok();
            let original = decimal(score)?.checked_sub(decimal(&from.minimum)?)?;
            let target = decimal(&converted)?.checked_sub(decimal(&to.minimum)?)?;
            let old_range = decimal(&from.maximum)?.checked_sub(decimal(&from.minimum)?)?;
            let new_range = decimal(&to.maximum)?.checked_sub(decimal(&to.minimum)?)?;
            if original.checked_mul(new_range)? != target.checked_mul(old_range)? {
                return None;
            }
            *score = converted;
        }
        (Field::Progress { axis }, value) => {
            let counters = |item: &Item| {
                item.counters()
                    .filter(|c| c.field == *axis)
                    .cloned()
                    .collect::<Vec<_>>()
            };
            match (counters(saved).as_slice(), counters(live).as_slice()) {
                ([], []) => {}
                ([before], [after])
                    if before.reference == after.reference && before.axis == after.axis =>
                {
                    if let Some(ItemValue::Count(n)) = value {
                        let numerator = u64::from(*n) * u64::from(after.ticks_per_unit.get());
                        let divisor = u64::from(before.ticks_per_unit.get());
                        if numerator % divisor != 0 {
                            return None;
                        }
                        *n = u32::try_from(numerator / divisor).ok()?;
                    }
                }
                _ => return None,
            }
        }
        _ => {}
    }
    Some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::catalog::RatingScale;

    #[test]
    fn a_new_scale_or_unit_allows_only_exact_conversions_for_the_affected_field() {
        let mut saved = Item {
            key: "entry".into(),
            addresses: vec![
                ContentAddress::reference("example://entry"),
                ContentAddress::counter("example://entry", "page", "position"),
            ],
            rating_scale: Some(RatingScale {
                minimum: "0".into(),
                minimum_exclusive: false,
                maximum: "10".into(),
                step: "1".into(),
            }),
            ..Default::default()
        };
        let mut live = saved.clone();
        live.rating_scale.as_mut().unwrap().maximum = "5".into();
        let rating = |score: &str| FieldValue {
            field: Field::Rating,
            value: Some(ItemValue::Rating(score.into())),
            changed_at: None,
        };
        assert_eq!(convert(&saved, &live, &rating("4")), Some(rating("2")));
        assert_eq!(convert(&saved, &live, &rating("5")), None);
        let ContentAddress::Counter(counter) = &mut saved.addresses[1] else {
            unreachable!()
        };
        counter.ticks_per_unit = 2.try_into().unwrap();
        let position = |n| FieldValue {
            field: Field::Progress {
                axis: counter.field.clone(),
            },
            value: Some(ItemValue::Count(n)),
            changed_at: None,
        };
        let position = [position(1), position(2), position(3), position(4)];
        assert_eq!(
            convert(&saved, &live, &position[3]),
            Some(position[1].clone())
        );
        assert_eq!(convert(&saved, &live, &position[2]), None);
        live.addresses.pop();
        assert!(same_identity(&saved, &live));
        assert_eq!(convert(&saved, &live, &position[3]), None);
        assert_eq!(convert(&saved, &live, &rating("4")), Some(rating("2")));
        live.addresses[0] = ContentAddress::reference("example://replacement");
        assert!(!same_identity(&saved, &live));
    }
}
