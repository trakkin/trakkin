mod passes;

use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::Meaning;
use uuid::Uuid;

use super::{
    Contributor, FindingKind, Findings, Preview, PreviewRequest, ProposedWrite, Resolver,
    Selection, WriteEffects,
    coverage::{Coverage, Graph, Incomplete},
    fields::{self, Decision, Resolution},
    policy::allowed,
    routes,
};
use crate::{
    models::{
        catalog::{Field, FieldValue, Item, ItemValue as Value, Profile, Status},
        sync::{Operation, WriteOrigin},
    },
    storage::sync::Lock,
};
use passes::Pass;

#[derive(Default)]
struct Progress {
    covered: Coverage,
    uncovered: Coverage,
    issues: super::coverage::Issues,
}

/// Source items that lead to an entry in a destination.
#[derive(Default)]
struct Reached {
    entries: BTreeSet<(Uuid, String)>,
    /// Those whose entry can hold progress.
    counted: BTreeSet<(Uuid, String)>,
    progress: BTreeSet<(Uuid, String)>,
}

struct Facts<'a> {
    observations: fields::Observations<'a>,
    ordinary: Progress,
    repeats: Progress,
    completed: Coverage,
    incomplete: Coverage,
}

struct Authority<'a> {
    request: &'a PreviewRequest,
    destination: Uuid,
    item: &'a Item,
    anchored: &'a BTreeMap<(Uuid, &'a str), &'a Item>,
    profile: Option<&'a Profile>,
    locks: &'a [Lock],
    create: bool,
}

pub(super) fn build_graph<'a>(
    items: &[(Uuid, Item)],
    meanings: impl IntoIterator<Item = &'a Meaning>,
) -> Graph {
    tracing::trace!(items = items.len(), "building decision graph");
    let mut graph = Graph::default();
    for relation in meanings {
        graph.mapping(relation);
    }
    graph
}

fn settle(
    graph: &Graph,
    request: &PreviewRequest,
    progress: Option<&super::Selected>,
    issues: &mut super::coverage::Issues,
    mut covered: Coverage,
    mut uncovered: Coverage,
) -> Result<(Coverage, Coverage), Incomplete> {
    let Some(progress) = progress else {
        return Ok((covered, uncovered));
    };
    graph.propagate(&mut covered, false, progress.resolver == Resolver::Union)?;
    graph.propagate(&mut uncovered, true, false)?;
    if progress.resolver == Resolver::Union {
        return covered.resolve(&uncovered, &request.sources, progress.resolver, issues);
    }
    let (mut resolved, _) =
        covered.resolve(&uncovered, &request.sources, progress.resolver, issues)?;
    graph.propagate(&mut resolved, false, true)?;
    resolved.resolve(&uncovered, &request.sources, progress.resolver, issues)
}

impl Progress {
    fn observe(&mut self, item: &Item, source: Uuid, destination: Uuid) -> Result<(), Incomplete> {
        self.covered.observe(item, source, destination, false)?;
        self.uncovered.observe(item, source, destination, true)
    }

    fn resolve(
        &mut self,
        graph: &Graph,
        request: &PreviewRequest,
        selected: Option<&super::Selected>,
    ) -> Result<(), Incomplete> {
        (self.covered, self.uncovered) = settle(
            graph,
            request,
            selected,
            &mut self.issues,
            std::mem::take(&mut self.covered),
            std::mem::take(&mut self.uncovered),
        )?;
        self.issues.propagate(graph)
    }

    fn contributors<'a>(&'a self, item: &'a Item) -> impl Iterator<Item = &'a Contributor> {
        self.covered
            .contributors(item)
            .chain(self.uncovered.contributors(item))
    }
}

impl<'a> Facts<'a> {
    fn capture(
        request: &PreviewRequest,
        items: &'a [(Uuid, Item)],
        graph: &Graph,
        destination: Uuid,
    ) -> Result<Self, Incomplete> {
        let mut observations = fields::Observations::default();
        let mut ordinary = Progress::default();
        let mut repeats = Progress::default();
        let mut completed = Coverage::default();
        let mut incomplete = Coverage::default();
        let progress = request
            .selections
            .iter()
            .find(|selected| selected.data == Selection::Progress);
        for (source, item) in items {
            if request.sources.contains(source) && !item.blocked.contains(&destination) {
                observations.insert(graph, item, *source, destination);
                if progress.is_some() {
                    if passes::repeating(item) {
                        if item
                            .state
                            .as_ref()
                            .and_then(|state| state.completed_passes())
                            .is_some()
                        {
                            repeats.observe(item, *source, destination)?;
                        }
                        continue;
                    }
                    ordinary.observe(item, *source, destination)?;
                    completed.observe_completion(item, *source, destination, false)?;
                    incomplete.observe_completion(item, *source, destination, true)?;
                }
            }
        }
        let (completed, incomplete) = settle(
            graph,
            request,
            progress,
            &mut ordinary.issues,
            completed,
            incomplete,
        )?;
        ordinary.resolve(graph, request, progress)?;
        if !repeats.covered.is_empty() || !repeats.uncovered.is_empty() {
            repeats.resolve(graph, request, progress)?;
        }
        graph.checked()?;
        Ok(Self {
            observations,
            ordinary,
            repeats,
            completed,
            incomplete,
        })
    }

    fn decide(
        &self,
        request: &PreviewRequest,
        destination: Uuid,
        item: &Item,
        findings: &mut Findings,
        reached: &mut Reached,
    ) -> (Pass, BTreeMap<Field, Resolution>) {
        let mut decisions = BTreeMap::new();
        let matches = self.observations.matched(item);
        let mut pass = Pass::select(request, item, &matches);
        let progress = if pass.uses_repeat_progress() {
            &self.repeats
        } else {
            &self.ordinary
        };
        let matched = || matches.iter().map(|(id, item)| (*id, item.key.clone()));
        reached.entries.extend(matched());
        for c in progress.contributors(item) {
            reached.progress.insert((c.source, c.item_key.clone()));
            if pass != Pass::Ordinary
                && !matches
                    .iter()
                    .any(|(id, source)| c.source == *id && c.item_key == source.key)
            {
                pass = Pass::Blocked;
            }
        }
        if request.selections.iter().any(|s| pass.blocks(s.data)) {
            findings.item(
                FindingKind::Safeguard, destination, item,
                Some("Repeat progress requires a single matching source, confirmed pass counts and compatible policy settings.".into()),
            );
        }
        for route in request
            .memberships
            .iter()
            .filter(|route| route.destination == destination)
        {
            decisions.insert(route.output(), fields::membership(item, &matches, route));
        }
        for selected in &request.selections {
            if pass.blocks(selected.data) {
                continue;
            }
            for field in fields::scalar_fields(selected.data) {
                decisions.insert(
                    field.clone(),
                    fields::resolve(item, &matches, &request.sources, field, selected.resolver),
                );
            }
            if selected.data != Selection::Progress {
                continue;
            }
            if item.counters().next().is_some() {
                reached.counted.extend(matched());
            }
            let (conflict, fallback) = progress.issues.check(item);
            if conflict {
                findings.item(
                    FindingKind::Conflict,
                    destination,
                    item,
                    Some(
                        "A source reports conflicting completion for the same mapped positions"
                            .into(),
                    ),
                );
                continue;
            }
            if fallback {
                findings.item(
                    FindingKind::PrecedenceFallback,
                    destination,
                    item,
                    Some(
                        "Trakkin used source order because it couldn't compare completion times."
                            .into(),
                    ),
                );
            }
            for counter in item.counters() {
                let axis = counter.field.as_str();
                let measured = progress
                    .covered
                    .progress(item, counter, request.progress_counting);
                if let Some(progress) = &measured
                    && progress.prefix < progress.highest
                {
                    findings.item(FindingKind::ProgressGap, destination, item, Some(format!(
                        "{axis}: gap at {}; contiguous progress stops at {}; the highest known position is {}.",
                        progress.prefix + 1, progress.prefix, progress.highest,
                    )));
                }
                let field = Field::Progress { axis: axis.into() };
                let decision = match measured {
                    Some(m) if m.count > 0 => {
                        known(field.clone(), Value::Count(m.count), m.contributors)
                    }
                    None if pass == Pass::Start => progress
                        .uncovered
                        .explicit_zero(counter)
                        .map_or(Resolution::Missing, |proof| {
                            known(field.clone(), Value::Count(0), proof)
                        }),
                    _ => Resolution::Missing,
                };
                decisions.insert(field, decision);
            }
            if pass == Pass::Ordinary
                && item
                    .state
                    .as_ref()
                    .is_some_and(|state| state.value(&Field::Completed).is_some())
            {
                let completion = self
                    .completed
                    .complete(item)
                    .map(|sources| (true, sources))
                    .or_else(|| self.incomplete.denied(item).map(|sources| (false, sources)));
                if completion.is_none() && progress.covered.contributors(item).next().is_some() {
                    findings.item(
                        FindingKind::UnsupportedDirection,
                        destination,
                        item,
                        Some("A total count doesn't say which items you completed.".into()),
                    );
                }
                decisions.insert(
                    Field::Completed,
                    completion.map_or(Resolution::Missing, |(flag, sources)| {
                        known(Field::Completed, Value::Flag(flag), sources)
                    }),
                );
            }
        }
        (pass, decisions)
    }
}

fn known(field: Field, value: Value, contributors: BTreeSet<Contributor>) -> Resolution {
    Resolution::Known(Decision {
        value: FieldValue {
            field,
            value: Some(value),
            changed_at: None,
        },
        contributors,
        fallback: false,
    })
}

pub(super) fn resolved_values(
    request: &PreviewRequest,
    items: &[(Uuid, Item)],
    graph: &Graph,
    destination: Uuid,
) -> Result<BTreeMap<String, BTreeMap<Field, FieldValue>>, Incomplete> {
    let facts = Facts::capture(request, items, graph, destination)?;
    Ok(items
        .iter()
        .filter(|(id, _)| *id == destination)
        .map(|(_, item)| {
            let values = facts
                .decide(
                    request,
                    destination,
                    item,
                    &mut Findings::default(),
                    &mut Reached::default(),
                )
                .1
                .into_iter()
                .filter_map(|(field, resolution)| match resolution {
                    Resolution::Known(decision) => Some((field, decision.value)),
                    _ => None,
                })
                .collect();
            (item.key.clone(), values)
        })
        .collect())
}

impl Authority<'_> {
    fn assess(&self, decision: Decision, pass: Pass, findings: &mut Findings) -> Option<Decision> {
        let value = &decision.value;
        let state = self.item.state.as_ref();
        let note = |findings: &mut Findings, kind| {
            findings.item(
                kind,
                self.destination,
                self.item,
                Some(field_name(&value.field)),
            )
        };
        if decision.fallback {
            findings.item(
                FindingKind::PrecedenceFallback,
                self.destination,
                self.item,
                Some(format!(
                    "{}: change times missing or tied; used source order.",
                    field_name(&value.field)
                )),
            );
        }
        if state.and_then(|state| state.value(&value.field)) == Some(&value.value) {
            return None;
        }
        let reason = if self.create && !self.request.rules.create_entries {
            FindingKind::EntryCreationDisabled
        } else if !allowed(&self.request.rules, state, value, pass == Pass::Start) {
            FindingKind::Safeguard
        } else if self.profile.is_some_and(|profile| {
            profile.maximum_writes == 0
                || !profile
                    .capabilities_for(self.item)
                    .is_some_and(|capabilities| {
                        (!self.create || capabilities.creatable) && capabilities.can_write(value)
                    })
        }) {
            FindingKind::UnsupportedField
        } else if (self.create
            && self
                .locks
                .iter()
                .any(|l| l.blocks_creation(WriteOrigin::Policy)))
            || WriteEffects::new(self.profile, routes::channel(&value.field), self.create)
                .blocked_by_lock(self.locks, std::slice::from_ref(value), false)
        {
            FindingKind::Locked
        } else {
            return Some(decision);
        };
        note(findings, reason);
        None
    }

    /// Dates to send along with a status, for services that would otherwise enter today.
    fn watch_dates(
        &self,
        accepted: &[Decision],
        watched: BTreeSet<Contributor>,
        open: &[Field],
    ) -> Vec<Decision> {
        let status = accepted.iter().find_map(|decision| {
            (decision.value.field == Field::Status).then_some(decision.value.value.as_ref()?)
        });
        let finished = match status {
            Some(Value::Status(Status::Active)) => false,
            Some(Value::Status(Status::Completed)) => true,
            _ => return Vec::new(),
        };
        let Some(profile) = self.profile.filter(|profile| {
            profile
                .write_effects
                .get(&Selection::Status)
                .is_some_and(|effect| effect.affects.contains(&Selection::Dates))
        }) else {
            return Vec::new();
        };
        let times = watched
            .iter()
            .map(|contributor| {
                contributor
                    .observation
                    .as_ref()
                    .filter(|observation| observation.field == Field::Completed)
                    .and(contributor.changed_at)
            })
            .collect::<Option<BTreeSet<_>>>()
            .unwrap_or_default();
        [
            (Field::Started, times.first()),
            (Field::Finished, times.last().filter(|_| finished)),
        ]
        .into_iter()
        .filter(|(field, _)| {
            open.contains(field)
                && profile
                    .capabilities_for(self.item)
                    .and_then(|capabilities| capabilities.field(field))
                    .is_some_and(|field| field.writable)
                && !self
                    .item
                    .state
                    .as_ref()
                    .is_some_and(|state| matches!(state.value(field), Some(Some(_))))
        })
        .filter_map(|(field, time)| {
            let day = chrono::DateTime::from_timestamp_millis(*time?)?
                .with_timezone(&chrono::Local)
                .date_naive();
            Some(Decision {
                value: FieldValue {
                    field,
                    value: Some(Value::Date(day.to_string())),
                    changed_at: None,
                },
                contributors: watched.clone(),
                fallback: false,
            })
        })
        .collect()
    }

    fn authorize(
        &self,
        (pass, decisions): (Pass, BTreeMap<Field, Resolution>),
        completed: Option<BTreeSet<Contributor>>,
        findings: &mut Findings,
    ) -> Option<ProposedWrite> {
        let stated =
            |field: &Field| !matches!(decisions.get(field), None | Some(Resolution::Missing));
        let direct_status = stated(&Field::Status);
        let mut open_dates = vec![Field::Started, Field::Finished];
        open_dates.retain(|field| !stated(field));
        let required = pass.required(self.item, &decisions);
        let mut accepted = Vec::new();
        for (field, resolution) in decisions {
            match resolution {
                Resolution::Known(decision) => {
                    accepted.extend(self.assess(decision, pass, findings))
                }
                Resolution::Conflict | Resolution::Invalid => findings.item(
                    FindingKind::Conflict,
                    self.destination,
                    self.item,
                    Some(field_name(&field)),
                ),
                Resolution::Missing => {}
            }
        }
        if required.is_none_or(|fields| {
            fields
                .iter()
                .any(|field| !accepted.iter().any(|d| &d.value.field == field))
        }) {
            accepted.retain(|d| {
                !matches!(
                    d.value.field,
                    Field::Status | Field::Progress { .. } | Field::Completions
                )
            });
            findings.item(
                FindingKind::Safeguard, self.destination, self.item,
                Some("Repeat transition requires a complete, writable set of progress and status changes.".into()),
            );
        }
        let advance = accepted
            .iter()
            .filter(|decision| {
                matches!(decision.value.field, Field::Progress { .. })
                    && matches!(decision.value.value, Some(Value::Count(1..)))
            })
            .flat_map(|d| d.contributors.iter().cloned())
            .collect::<BTreeSet<_>>();
        let current = self
            .item
            .state
            .as_ref()
            .and_then(|state| state.value(&Field::Status))
            .and_then(Option::as_ref);
        let has_status = self.profile.is_none_or(|profile| {
            profile
                .capabilities_for(self.item)
                .and_then(|capabilities| capabilities.field(&Field::Status))
                .is_some_and(|field| field.writable)
        });
        if self.request.rules.derive_status
            && has_status
            && !direct_status
            && !advance.is_empty()
            && !matches!(
                current,
                Some(Value::Status(
                    Status::Paused | Status::Dropped | Status::Repeating | Status::Completed
                ))
            )
        {
            let (status, contributors) = match &completed {
                Some(proof) => (Status::Completed, proof | &advance),
                None => (Status::Active, advance.clone()),
            };
            let inferred = Decision {
                value: FieldValue {
                    field: Field::Status,
                    value: Some(Value::Status(status)),
                    changed_at: None,
                },
                contributors,
                fallback: false,
            };
            accepted.extend(self.assess(inferred, pass, findings));
        }
        if pass == Pass::Ordinary {
            let watched = if advance.is_empty() {
                completed.unwrap_or_default()
            } else {
                advance
            };
            for date in self.watch_dates(&accepted, watched, &open_dates) {
                accepted.extend(self.assess(date, pass, findings));
            }
        }
        if !dates_valid(self.item, accepted.iter().map(|decision| &decision.value)) {
            accepted.retain(|d| !matches!(d.value.field, Field::Started | Field::Finished));
            findings.item(
                FindingKind::Safeguard,
                self.destination,
                self.item,
                Some("Start date must not follow finish date.".into()),
            );
        }
        if accepted.is_empty() {
            return None;
        }
        let mut contributors = BTreeSet::new();
        let fields: Vec<_> = accepted
            .into_iter()
            .map(|decision| {
                contributors.extend(decision.contributors.into_iter().map(|mut contributor| {
                    contributor.destination_field = Some(decision.value.field.clone());
                    contributor.matched_via = self
                        .anchored
                        .get(&(contributor.source, contributor.item_key.as_str()))
                        .and_then(|item| item.matched_via(&self.destination));
                    contributor
                }));
                decision.value
            })
            .collect();
        let effects = WriteEffects::for_fields(self.profile, &fields, self.create);
        Some(ProposedWrite {
            mutation: self.profile.and_then(|p| p.mutation.clone()),
            interpretation: self.item.interpretation(),
            derived_status: !direct_status && fields.iter().any(|f| f.field == Field::Status),
            references: self.item.identity_roots(),
            destination: self.destination,
            item_key: self.item.key.clone(),
            title: self.item.title.clone(),
            progress_counters: self.item.scaled_counters(&fields),
            before: effects.before(self.item, &fields),
            effects,
            fields,
            events: Vec::new(),
            contributors,
            removal_source: None,
            guard_revision: None,
            operation: if self.create {
                Operation::Create
            } else {
                Operation::Update
            },
            origin: WriteOrigin::Policy,
            locks: Vec::new(),
        })
    }
}

pub(super) fn dates_valid<'a>(
    item: &'a Item,
    accepted: impl Iterator<Item = &'a FieldValue> + Clone,
) -> bool {
    let date = |field| {
        accepted
            .clone()
            .find(|d| d.field == field)
            .map(|d| &d.value)
            .or_else(|| item.state.as_ref()?.value(&field))
            .and_then(Option::as_ref)
    };
    let day = |value: &Value| match value {
        Value::Date(text) => time::Date::parse(
            text,
            time::macros::format_description!("[year]-[month]-[day]"),
        )
        .ok(),
        Value::Instant(ms) => {
            time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(*ms) * 1_000_000)
                .ok()
                .map(|instant| instant.date())
        }
        _ => None,
    };
    match (date(Field::Started), date(Field::Finished)) {
        (Some(Value::Instant(start)), Some(Value::Instant(end))) => start <= end,
        (Some(start), Some(end)) => day(start).zip(day(end)).is_some_and(|(a, b)| a <= b),
        _ => true,
    }
}

pub fn plan<'a>(
    request: &PreviewRequest,
    items: &[(Uuid, Item)],
    meanings: impl IntoIterator<Item = &'a Meaning>,
) -> Preview {
    plan_with_graph(
        request,
        items,
        &build_graph(items, meanings),
        None,
        &BTreeMap::new(),
    )
    .unwrap_or_else(|_| {
        let mut findings = Findings::default();
        findings.note(
            FindingKind::PlanningFailed,
            None,
            "Incomplete mapping computation; no writes are authorized",
        );
        Preview {
            writes: Vec::new(),
            findings,
            evidence: None,
        }
    })
}

pub(super) fn plan_with_graph(
    request: &PreviewRequest,
    items: &[(Uuid, Item)],
    graph: &Graph,
    profiles: Option<&BTreeMap<Uuid, Profile>>,
    locks: &BTreeMap<(Uuid, String), Vec<Lock>>,
) -> Result<Preview, Incomplete> {
    let anchored = items
        .iter()
        .filter(|(_, item)| !item.anchors.is_empty())
        .map(|(library, item)| ((*library, item.key.as_str()), item))
        .collect::<BTreeMap<_, _>>();
    let mut reached = Reached::default();
    let mut findings = Findings::default();
    let mut writes = Vec::new();
    for target in &request.destinations {
        let facts = Facts::capture(request, items, graph, *target)?;
        for (destination, item) in items.iter().filter(|(id, _)| id == target) {
            let profile = profiles.and_then(|profiles| profiles.get(destination));
            if profiles.is_some() && (profile.is_none() || item.state.is_none()) {
                continue;
            }
            let decisions = facts.decide(request, *destination, item, &mut findings, &mut reached);
            let authority = Authority {
                request,
                destination: *destination,
                item,
                anchored: &anchored,
                profile,
                locks: locks
                    .get(&(*destination, item.key.clone()))
                    .map_or(&[], Vec::as_slice),
                create: item.state.as_ref().is_some_and(|state| !state.tracked),
            };
            writes.extend(authority.authorize(
                decisions,
                facts.completed.complete(item),
                &mut findings,
            ));
        }
    }
    if !request.memberships.is_empty()
        || request
            .selections
            .iter()
            .any(|selected| selected.data != Selection::History)
    {
        let unmatched = items.iter().filter(|(source, item)| {
            request.sources.contains(source)
                && item.state.as_ref().is_some_and(|state| {
                    state.tracked
                        && state.fields.iter().any(|value| {
                            !matches!(
                                value.value,
                                None | Some(Value::Flag(false) | Value::Count(0))
                            ) && (request.selections.iter().any(|selected| {
                                Some(selected.data) == routes::channel(&value.field)
                            }) || request
                                .memberships
                                .iter()
                                .any(|route| route.includes(*source, value)))
                        })
                })
                && !reached.entries.contains(&(*source, item.key.clone()))
                && !reached.progress.contains(&(*source, item.key.clone()))
        });
        // Without permission to add entries, Trakkin doesn't look up what the destination could match.
        let kind = if request.rules.create_entries {
            FindingKind::NoDestinationMatch
        } else {
            FindingKind::EntryCreationDisabled
        };
        for (source, item) in unmatched {
            findings.item(kind, *source, item, None);
        }
        for (source, item) in items {
            let key = (*source, item.key.clone());
            if reached.counted.contains(&key)
                && !reached.progress.contains(&key)
                && item.state.as_ref().is_some_and(|state| {
                    state.tracked
                        && state.fields.iter().any(|value| {
                            matches!(value.field, Field::Progress { .. })
                                && matches!(value.value, Some(Value::Count(1..)))
                        })
                })
            {
                findings.item(
                    FindingKind::NoDestinationMatch,
                    *source,
                    item,
                    Some(
                        "This title is matched, but its progress isn't. Map its parts too, such as episodes or chapters."
                            .into(),
                    ),
                );
            }
        }
    }
    graph.checked()?;
    Ok(Preview {
        writes,
        findings,
        evidence: None,
    })
}

pub(super) fn field_name(field: &Field) -> String {
    match field {
        Field::Progress { axis } => return format!("Progress ({axis})"),
        Field::Membership { list } => return format!("List ({list})"),
        Field::Note => "Note",
        Field::Completed => "Completion",
        Field::Completions => "Times completed",
        Field::Status => "List status",
        Field::Rating => "Rating",
        Field::Started => "Start date",
        Field::Finished => "Finish date",
        Field::Tracking => "Library entry",
        Field::NamedFlag { reference } | Field::NamedCount { reference } => reference,
    }
    .into()
}
