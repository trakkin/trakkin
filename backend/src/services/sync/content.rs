use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use num_rational::BigRational;
use trakkin_mappings_language::{
    Alignment, Domain, Fragment, Interval, Meaning, NativeRef, Operator, Polarity, Relation,
    contradicts,
};
use uuid::Uuid;

use super::{
    FindingKind, Findings, PreviewRequest,
    acquire::{self, LookupStatus, Lookups},
    coverage::{Graph, UnitKey, address_unit, item_units},
};
use crate::{
    error::ApplicationError,
    models::catalog::{ContentAddress, IdentifierPrecedence, Item, Profile},
    storage::mappings::ContentMappings,
};

pub(super) struct Matching<'a> {
    pub lookups: Option<&'a Lookups>,
    request: &'a PreviewRequest,
    counterparts: BTreeMap<Uuid, BTreeSet<Uuid>>,
    profiles: &'a BTreeMap<Uuid, Profile>,
    precedences: &'a BTreeMap<Uuid, IdentifierPrecedence>,
}

#[derive(Default)]
struct Components {
    nodes: BTreeMap<String, usize>,
    parents: Vec<usize>,
}

#[derive(Default)]
struct Reach {
    holders: BTreeSet<Uuid>,
    namespaces: BTreeSet<String>,
}

impl<'a> Matching<'a> {
    pub(super) fn new(
        request: &'a PreviewRequest,
        profiles: &'a BTreeMap<Uuid, Profile>,
        precedences: &'a BTreeMap<Uuid, IdentifierPrecedence>,
    ) -> Self {
        let mut counterparts = BTreeMap::<Uuid, BTreeSet<Uuid>>::new();
        let routes = request
            .sources
            .iter()
            .flat_map(|&source| request.destinations.iter().map(move |&d| (source, d)))
            .chain(
                request
                    .memberships
                    .iter()
                    .map(|route| (route.source, route.destination)),
            );
        for (source, destination) in routes.filter(|(source, destination)| source != destination) {
            counterparts.entry(source).or_default().insert(destination);
            counterparts.entry(destination).or_default().insert(source);
        }
        Self {
            lookups: None,
            request,
            counterparts,
            profiles,
            precedences,
        }
    }

    fn lookup(
        &self,
        source: Uuid,
        item: &Item,
        destination: Uuid,
        keys: &BTreeSet<UnitKey>,
    ) -> LookupStatus {
        let Some(lookups) = self.lookups else {
            return LookupStatus::Complete;
        };
        if !self.request.destinations.contains(&destination) {
            return LookupStatus::Complete;
        }
        let mut status = LookupStatus::Complete;
        for (domain, _) in keys {
            let root = domain.root().as_str();
            match lookups.get(&destination).and_then(|done| done.get(root)) {
                Some(LookupStatus::Failed) => return LookupStatus::Failed,
                None if root
                    .split_once("://")
                    .is_some_and(|(ns, _)| self.acquires(&destination, ns))
                    && acquire::eligible(self.request, source, destination, item) =>
                {
                    status = LookupStatus::Pending
                }
                _ => {}
            }
        }
        status
    }

    fn acquires(&self, library: &Uuid, namespace: &str) -> bool {
        self.profiles
            .get(library)
            .is_some_and(|profile| profile.acquires(namespace))
    }
}

impl Components {
    fn new<'a>(meanings: &[Arc<Meaning>], held: impl Iterator<Item = &'a String>) -> Self {
        let mut components = Self::default();
        for meaning in meanings
            .iter()
            .filter(|meaning| meaning.operator.polarity == Polarity::Assert)
        {
            let roots = meaning
                .left
                .iter()
                .chain(&meaning.right)
                .map(|interval| components.node(interval.domain.root().as_str()))
                .collect::<Vec<_>>();
            for pair in roots.windows(2) {
                components.join(pair[0], pair[1]);
            }
        }
        for root in held {
            components.node(root);
        }
        for node in 0..components.parents.len() {
            components.parents[node] = components.find(node);
        }
        components
    }

    fn node(&mut self, root: &str) -> usize {
        if let Some(&node) = self.nodes.get(root) {
            return node;
        }
        let node = self.parents.len();
        self.parents.push(node);
        self.nodes.insert(root.to_owned(), node);
        node
    }

    fn find(&mut self, mut node: usize) -> usize {
        while self.parents[node] != node {
            self.parents[node] = self.parents[self.parents[node]];
            node = self.parents[node];
        }
        node
    }

    fn join(&mut self, left: usize, right: usize) {
        let (left, right) = (self.find(left), self.find(right));
        self.parents[left] = right;
    }

    fn component(&self, root: &str) -> Option<usize> {
        self.nodes.get(root).map(|&node| self.parents[node])
    }
}

pub(super) fn roots(items: &[(Uuid, Item)]) -> Vec<String> {
    items
        .iter()
        .flat_map(|(_, item)| item.address_roots())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

pub(super) fn apply(
    context: ContentMappings,
    items: &mut [(Uuid, Item)],
    matching: &Matching<'_>,
) -> Result<(Vec<Arc<Meaning>>, Findings), ApplicationError> {
    let mut findings = Findings::default();
    for (source, item) in &mut *items {
        if !context.unavailable.is_empty()
            && !context.unavailable.is_disjoint(&item.identity_roots())
        {
            quarantine(
                &mut findings,
                *source,
                item,
                "Trakkin couldn't resolve the mappings for this item.",
            );
            continue;
        }
        let mut counters = BTreeSet::new();
        let invalid = item.addresses.iter().any(|address| match address {
            ContentAddress::Counter(counter) => {
                counter.interval(1).is_none()
                    || counter.field.is_empty()
                    || !counters.insert(&counter.field)
            }
            _ => address_unit(address).is_none(),
        });
        if invalid {
            quarantine(
                &mut findings,
                *source,
                item,
                "The provider's references don't identify a unique position or progress counter.",
            );
        }
    }
    for message in context.diagnostics {
        findings.note(FindingKind::MappingDiagnostic, None, message);
    }
    tracing::trace!(
        items = items.len(),
        relations = context.meanings.len(),
        "building identity graph"
    );
    let mut graph = Graph::default();
    for meaning in &context.meanings {
        graph.mapping(meaning);
    }
    anchor(
        &graph,
        &context.meanings,
        items,
        matching,
        &context.unavailable,
        &context.denials,
        &mut findings,
    );
    for (source, item) in &mut *items {
        let units = item_units(item);
        if units.iter().enumerate().any(|(index, left)| {
            units[..index]
                .iter()
                .any(|right| rejected_alias(left, right, &context.denials))
        }) {
            quarantine(
                &mut findings,
                *source,
                item,
                "The provider treats these references as the same item, but an active mapping says they differ.",
            );
        } else {
            graph.check_item(item);
        }
    }
    let aligned = alignments(items, &context.meanings, &context.denials);
    for meaning in &aligned {
        graph.mapping(meaning);
    }
    let mut rejected = BTreeMap::<UnitKey, Vec<UnitKey>>::new();
    for denial in &context.denials {
        if let ([left], [right]) = (denial.left.as_slice(), denial.right.as_slice())
            && let (Some(a), Some(b)) = (whole_key(left), whole_key(right))
            && rejected_alias(left, right, std::slice::from_ref(denial))
        {
            rejected.entry(a).or_default().push(b);
        }
    }
    let mut checked = BTreeMap::<UnitKey, bool>::new();
    for (source, item) in items {
        let Some(unit) = item_units(item).into_iter().next() else {
            continue;
        };
        let key = (unit.domain.clone(), unit.lower.clone());
        let conflicting = if let Some(&conflicting) = checked.get(&key) {
            conflicting
        } else {
            let (component, incompatible) = graph.identity_component(unit);
            let conflicting = incompatible
                || component.iter().any(|key| {
                    rejected
                        .get(key)
                        .into_iter()
                        .flatten()
                        .any(|opponent| component.contains(opponent))
                });
            checked.extend(component.into_iter().map(|key| (key, conflicting)));
            conflicting
        };
        if conflicting {
            quarantine(
                &mut findings,
                *source,
                item,
                "These references link conflicting positions or contradict an active mapping.",
            );
        }
    }
    graph.checked()?;
    let mut meanings = context.meanings;
    meanings.extend(aligned.into_iter().map(Arc::new));
    Ok((meanings, findings))
}

fn anchor(
    graph: &Graph,
    meanings: &[Arc<Meaning>],
    items: &mut [(Uuid, Item)],
    matching: &Matching<'_>,
    unavailable: &BTreeSet<String>,
    denials: &[Meaning],
    findings: &mut Findings,
) {
    let mut index = BTreeMap::<UnitKey, Vec<(Uuid, usize)>>::new();
    let mut held = BTreeMap::<String, BTreeSet<Uuid>>::new();
    for (position, (library, item)) in items.iter().enumerate() {
        for unit in item
            .addresses
            .iter()
            .chain(&item.alternates)
            .filter_map(address_unit)
        {
            held.entry(unit.domain.root().to_string())
                .or_default()
                .insert(*library);
            index
                .entry((unit.domain, unit.lower))
                .or_default()
                .push((*library, position));
        }
    }
    let components = Components::new(meanings, held.keys());
    let mut reaches = BTreeMap::<usize, Reach>::new();
    for (root, &node) in &components.nodes {
        let reach = reaches.entry(components.parents[node]).or_default();
        reach.holders.extend(held.get(root).into_iter().flatten());
        if let Some((namespace, _)) = root.split_once("://") {
            reach.namespaces.insert(namespace.to_owned());
        }
    }
    let connects = |counterpart: &Uuid, root: &str| {
        components
            .component(root)
            .and_then(|component| reaches.get(&component))
            .is_some_and(|reach| {
                reach.holders.contains(counterpart)
                    || reach
                        .namespaces
                        .iter()
                        .any(|namespace| matching.acquires(counterpart, namespace))
            })
    };
    let reached = |counterparts: &BTreeSet<Uuid>, units: &BTreeSet<UnitKey>| {
        let mut entries = BTreeMap::<Uuid, BTreeSet<usize>>::new();
        for &(other, position) in units
            .iter()
            .flat_map(|key| index.get(key).into_iter().flatten())
        {
            if counterparts.contains(&other) {
                entries.entry(other).or_default().insert(position);
            }
        }
        entries
    };
    let mut anchored = Vec::new();
    for (position, (library, item)) in items.iter().enumerate() {
        let Some(counterparts) = matching.counterparts.get(library) else {
            continue;
        };
        let mut identifiers: Vec<_> = item.addresses.iter().filter_map(address_unit).collect();
        let native = graph.equivalent_units(identifiers.clone());
        let mut own = reached(counterparts, &native);
        let mut decided = BTreeMap::new();
        let mut blocked = BTreeSet::new();
        for counterpart in counterparts {
            let entries = own.remove(counterpart).unwrap_or_default();
            let lookup = matching.lookup(*library, item, *counterpart, &native);
            if lookup == LookupStatus::Failed {
                blocked.insert(*counterpart);
            } else if matching.request.destinations.contains(counterpart) && entries.len() > 1 {
                blocked.insert(*counterpart);
                findings.item(
                    FindingKind::IdentifierConflict,
                    *library,
                    item,
                    Some("Several destination entries match this item's identifiers.".into()),
                );
            } else if !entries.is_empty() || lookup == LookupStatus::Pending {
                decided.insert(*counterpart, (None, entries));
            }
        }
        let ranked = matching.precedences.get(library).map_or_else(
            || item.alternates.iter().collect(),
            |precedence| precedence.rank(&item.alternates),
        );
        let mut anchors = BTreeMap::new();
        let mut provisional = BTreeMap::new();
        let mut trusted = BTreeSet::new();
        for (candidate, unit) in ranked
            .into_iter()
            .filter_map(|candidate| Some((candidate, address_unit(candidate)?)))
            .take_while(|(_, unit)| !unavailable.contains(unit.domain.root().as_str()))
        {
            let root = unit.domain.root().to_string();
            // A missing higher-priority identifier can still rule out an alternate.
            let denied = !denials.is_empty()
                && identifiers
                    .iter()
                    .any(|other| rejected_alias(other, &unit, denials));
            if !denials.is_empty() {
                identifiers.push(unit.clone());
            }
            let keys = graph.equivalent_units(vec![unit]);
            let mut entries = reached(counterparts, &keys);
            if let Some((_, (decider, _))) = decided.iter().find(|(counterpart, (_, matched))| {
                !matched.is_empty()
                    && entries
                        .get(counterpart)
                        .is_some_and(|lower| !lower.is_subset(matched))
            }) {
                findings.item(
                    FindingKind::IdentifierConflict,
                    *library,
                    item,
                    Some(format!(
                        "{} points to a different entry than {}, which Trakkin used to match this item.",
                        candidate.location(),
                        decider.map_or("the item's own identifier", ContentAddress::location),
                    )),
                );
                continue;
            }
            let mut accepted = false;
            for counterpart in counterparts {
                if blocked.contains(counterpart) || !connects(counterpart, &root) {
                    continue;
                }
                let matched = entries.remove(counterpart).unwrap_or_default();
                if decided.contains_key(counterpart) {
                    accepted |= !denied && !matched.is_empty();
                    continue;
                }
                if denied {
                    blocked.insert(*counterpart);
                    findings.item(
                        FindingKind::MappingDiagnostic,
                        *library,
                        item,
                        Some(format!(
                            "An active mapping rules out {} for this item.",
                            candidate.location()
                        )),
                    );
                    continue;
                }
                let lookup = matching.lookup(*library, item, *counterpart, &keys);
                if lookup == LookupStatus::Failed {
                    blocked.insert(*counterpart);
                    continue;
                }
                if matching.request.destinations.contains(counterpart) && matched.len() > 1 {
                    findings.item(
                        FindingKind::IdentifierConflict,
                        *library,
                        item,
                        Some(format!(
                            "Several destination entries match {}.",
                            candidate.location()
                        )),
                    );
                    blocked.insert(*counterpart);
                    continue;
                }
                if matched.is_empty() && lookup != LookupStatus::Pending {
                    // An explicit range or counter mapping may connect without an exact catalog item.
                    provisional.entry(*counterpart).or_insert(candidate);
                    continue;
                }
                decided.insert(*counterpart, (Some(candidate), matched));
                anchors.insert(*counterpart, candidate.clone());
                accepted = true;
            }
            if accepted {
                trusted.insert(root);
            }
        }
        for (counterpart, candidate) in provisional {
            if !blocked.contains(&counterpart) && !decided.contains_key(&counterpart) {
                if let Some(root) = candidate.root() {
                    trusted.insert(root.into_owned());
                }
                anchors.insert(counterpart, candidate.clone());
            }
        }
        anchored.push((position, anchors, trusted, blocked));
    }
    for (position, anchors, trusted, blocked) in anchored {
        let item = &mut items[position].1;
        item.anchors = anchors;
        item.trusted = trusted;
        item.blocked = blocked;
    }
}

fn alignments(
    items: &[(Uuid, Item)],
    meanings: &[Arc<Meaning>],
    denials: &[Meaning],
) -> Vec<Meaning> {
    let explicit = meanings
        .iter()
        .map(Arc::as_ref)
        .chain(denials)
        .collect::<Vec<_>>();
    let mut alignments = Vec::new();
    for (own, alternate) in items
        .iter()
        .flat_map(|(_, item)| item.aligned_counters())
        .collect::<BTreeSet<_>>()
    {
        let (Some(origin), Some(target)) = (own.domain(), alternate.domain()) else {
            continue;
        };
        if explicit
            .iter()
            .any(|meaning| relates(meaning, origin.root(), target.root()))
        {
            continue;
        }
        let open = |domain| Interval {
            domain,
            lower: BigRational::from_integer(1.into()),
            upper: None,
        };
        alignments.push(identity(
            open(origin),
            open(target),
            BigRational::new(
                own.ticks_per_unit.get().into(),
                alternate.ticks_per_unit.get().into(),
            ),
        ));
    }
    alignments
}

fn relates(meaning: &Meaning, own: &NativeRef, alternate: &NativeRef) -> bool {
    let holds = |side: &[Interval], root: &NativeRef| {
        side.iter().any(|interval| {
            !matches!(interval.domain, Domain::Id(_)) && interval.domain.root() == root
        })
    };
    (holds(&meaning.left, own) && holds(&meaning.right, alternate))
        || (holds(&meaning.left, alternate) && holds(&meaning.right, own))
}

fn identity(left: Interval, right: Interval, slope: BigRational) -> Meaning {
    Meaning {
        operator: Operator {
            relation: Relation::Eq,
            polarity: Polarity::Assert,
        },
        left: vec![left.clone()],
        right: vec![right.clone()],
        alignment: Alignment::Positional(vec![Fragment {
            origin: left,
            target: right,
            slope,
        }]),
    }
}

fn whole_key(unit: &Interval) -> Option<UnitKey> {
    unit.is_whole_position()
        .then(|| (unit.domain.clone(), unit.lower.clone()))
}

fn rejected_alias(left: &Interval, right: &Interval, denials: &[Meaning]) -> bool {
    if left == right || denials.is_empty() {
        return false;
    }
    let alias = identity(
        left.clone(),
        right.clone(),
        BigRational::from_integer(1.into()),
    );
    denials.iter().any(|denied| contradicts(&alias, denied))
}

fn quarantine(findings: &mut Findings, source: Uuid, item: &mut Item, detail: &str) {
    findings.item(
        FindingKind::MappingDiagnostic,
        source,
        item,
        Some(detail.into()),
    );
    item.addresses.clear();
    item.alternates.clear();
    item.anchors.clear();
    item.trusted.clear();
}
