use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::{
    Contributor, FindingKind, Preview, PreviewRequest, ProposedWrite,
    coverage::{Graph, UnitKey, item_units, source_units, whole},
};
use crate::models::{
    catalog::{CatalogEvent, EventKind, Field, Item, ItemValue, Moment, Profile},
    sync::{Operation, WriteOrigin},
};

pub const HISTORY_TOLERANCE: i64 = 2_000;

pub(super) fn plan(
    request: &PreviewRequest,
    graph: &Graph,
    items: &[(Uuid, Item)],
    profiles: &BTreeMap<Uuid, Profile>,
    events: Vec<(Uuid, CatalogEvent)>,
) -> Preview {
    let mut preview = Preview {
        writes: Vec::new(),
        findings: Default::default(),
        evidence: None,
    };
    let mut destination_times = BTreeMap::<(Uuid, String), BTreeSet<i64>>::new();
    let mut source_events = Vec::new();
    for (source, record) in events {
        let event = &record.event;
        if let (EventKind::Completed, Moment::Instant(time), Some(item)) =
            (event.kind, &event.time, &event.item)
        {
            if request.destinations.contains(&source) {
                destination_times
                    .entry((source, item.clone()))
                    .or_default()
                    .insert(*time);
            }
            if request.sources.contains(&source)
                && profiles
                    .get(&source)
                    .is_some_and(|profile| profile.list_events)
            {
                source_events.push((source, record));
            }
        } else if request.sources.contains(&source) {
            preview.findings.note(
                FindingKind::HistoryUnsupported,
                Some(source),
                "To sync history, Trakkin needs the item and the exact time you completed it.",
            );
        }
    }
    let definitions: BTreeMap<_, _> = items
        .iter()
        .map(|(source, item)| ((*source, item.key.as_str()), item))
        .collect();
    let mut targets = BTreeMap::<UnitKey, Vec<(Uuid, &Item)>>::new();
    for (destination, item) in items {
        if !request.destinations.contains(destination) {
            continue;
        }
        if profiles.get(destination).is_some_and(|profile| {
            profile.write_events
                && profile
                    .capabilities_for(item)
                    .is_some_and(|capabilities| capabilities.append_history)
        }) {
            for interval in item_units(item) {
                targets
                    .entry((interval.domain, interval.lower))
                    .or_default()
                    .push((*destination, item));
            }
        }
    }
    for &destination in &request.destinations {
        if profiles
            .get(&destination)
            .is_some_and(|profile| !profile.write_events)
        {
            preview.findings.note(
                FindingKind::HistoryUnsupported,
                Some(destination),
                "This library doesn't support adding plays to its history.",
            );
        }
    }
    let mut first_watches = BTreeSet::new();
    let mut translated = BTreeMap::new();
    for (source, CatalogEvent { id, mut event }) in source_events {
        let (Some(native), Moment::Instant(time)) = (event.item.as_deref(), &event.time) else {
            continue;
        };
        let time = *time;
        let origin = definitions.get(&(source, native));
        if profiles[&source].first_watch_only
            && !origin
                .and_then(|item| item.state.as_ref())
                .is_some_and(|state| {
                    state.tracked
                        && state.value(&Field::Completed) == Some(&Some(ItemValue::Flag(true)))
                })
        {
            continue;
        }
        for &destination in &request.destinations {
            let units = origin.map_or_else(
                || {
                    event
                        .references
                        .iter()
                        .filter(|reference| profiles[&source].declares(reference))
                        .filter_map(|reference| whole(reference))
                        .collect()
                },
                |item| source_units(item, destination),
            );
            let key = units
                .iter()
                .map(|unit| (unit.domain.clone(), unit.lower.clone()))
                .collect::<BTreeSet<_>>();
            let items = translated.entry((destination, key)).or_insert_with(|| {
                let mut matches = BTreeMap::new();
                for unit in graph.equivalent_units(units) {
                    for &(library, item) in targets.get(&unit).into_iter().flatten() {
                        if library == destination {
                            matches.insert(item.key.as_str(), item);
                        }
                    }
                }
                matches
            });
            if items.is_empty() {
                preview.findings.note(
                    FindingKind::NoDestinationMatch,
                    Some(destination),
                    "No item in the destination matches this play.",
                );
                continue;
            };
            let Some(&item) = items.values().next().filter(|_| items.len() == 1) else {
                preview.findings.note(
                    FindingKind::Conflict,
                    Some(destination),
                    "More than one destination item matches this play.",
                );
                continue;
            };
            let profile = &profiles[&destination];
            let create = item.state.as_ref().is_some_and(|state| !state.tracked);
            if create
                && (!request.rules.create_entries
                    || !profile
                        .capabilities_for(item)
                        .is_some_and(|caps| caps.creatable))
            {
                preview.findings.note(
                    FindingKind::EntryCreationDisabled,
                    Some(destination),
                    "Adding this play would create a library entry.",
                );
                continue;
            }
            let target = (destination, item.key.clone());
            // The snapshot is ordered oldest first. Keep only the earliest mapped play.
            if (profile.first_watch_only || profiles[&source].first_watch_only)
                && (destination_times.contains_key(&target)
                    || item.state.as_ref().and_then(|s| s.value(&Field::Completed))
                        == Some(&Some(ItemValue::Flag(true)))
                    || !first_watches.insert(target.clone()))
            {
                continue;
            }
            if let Some(times) = destination_times.get(&target)
                && times
                    .range(
                        time.saturating_sub(HISTORY_TOLERANCE)
                            ..=time.saturating_add(HISTORY_TOLERANCE),
                    )
                    .next()
                    .is_some()
            {
                preview.findings.note(
                    FindingKind::Conflict,
                    Some(destination),
                    "The destination already lists a play around this time. Trakkin skipped it to avoid a duplicate.",
                );
                continue;
            }
            let contributor = Contributor {
                source,
                item_key: native.to_owned(),
                changed_at: Some(time),
                observation: None,
                progress_counter: None,
                scale: None,
                destination_field: None,
                rounded: false,
                matched_via: origin.and_then(|item| item.matched_via(&destination)),
            };
            event.id = Some(id.to_string());
            let mut translated = event.clone();
            translated.item = Some(item.key.clone());
            translated.references.clear();
            let effects =
                super::WriteEffects::new(Some(profile), [super::Selection::History], create);
            preview.writes.push(ProposedWrite {
                mutation: profile.mutation.clone(),
                interpretation: item.interpretation(),
                derived_status: false,
                references: item.identity_roots(),
                destination,
                item_key: item.key.clone(),
                title: item.title.clone(),
                progress_counters: Vec::new(),
                fields: Vec::new(),
                events: vec![translated],
                contributors: BTreeSet::from([contributor]),
                before: effects.before(item, &[]),
                removal_source: None,
                guard_revision: None,
                operation: if create {
                    Operation::Create
                } else {
                    Operation::AppendEvent
                },
                origin: WriteOrigin::Policy,
                effects,
                locks: Vec::new(),
            });
        }
    }
    preview
}
