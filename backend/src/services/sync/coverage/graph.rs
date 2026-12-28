use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicUsize, Ordering},
};

use num_rational::BigRational;
use trakkin_mappings_language::{
    Alignment, Domain, Fragment, Interval, Meaning, Polarity, Relation,
};

use super::{Coverage, Incomplete, Issues, MAX_WORK, UnitKey, item_units};
use crate::models::catalog::Item;

#[derive(Default)]
pub(crate) struct Graph {
    traversal: AtomicUsize,
    fragments: Vec<Fragment>,
    collectives: Vec<(Vec<Interval>, Vec<Interval>)>,
    negative_fragments: Vec<Fragment>,
    unit_equivalences: BTreeMap<UnitKey, Vec<Interval>>,
    range_equivalences: BTreeMap<Domain, Vec<(Interval, Interval)>>,
}

impl Graph {
    pub(crate) fn mapping(&mut self, meaning: &Meaning) {
        if meaning.operator.polarity != Polarity::Assert {
            return;
        }
        let reversible = meaning.operator.relation == Relation::Eq;
        match &meaning.alignment {
            Alignment::Positional(fragments) => {
                let exact = meaning.exact();
                for fragment in fragments {
                    if exact {
                        self.equivalence(fragment);
                    }
                    if reversible {
                        self.fragments.push(fragment.reversed());
                    }
                    self.fragments.push(fragment.clone());
                }
            }
            Alignment::Collective => {
                self.collectives
                    .push((meaning.left.clone(), meaning.right.clone()));
                if reversible {
                    self.collectives
                        .push((meaning.right.clone(), meaning.left.clone()));
                }
            }
        }
    }

    fn equivalence(&mut self, fragment: &Fragment) {
        let Fragment { origin, target, .. } = fragment;
        if origin == target {
            return;
        }
        self.negative_fragments
            .extend([fragment.clone(), fragment.reversed()]);
        for (from, to) in [(origin, target), (target, origin)] {
            if origin.is_whole_position() {
                self.unit_equivalences
                    .entry((from.domain.clone(), from.lower.clone()))
                    .or_default()
                    .push(to.clone());
            } else {
                self.range_equivalences
                    .entry(from.domain.clone())
                    .or_default()
                    .push((from.clone(), to.clone()));
            }
        }
    }

    pub(crate) fn check_item(&mut self, item: &Item) {
        let units = item_units(item);
        if let Some(first) = units.first() {
            for alias in &units[1..] {
                self.equivalence(&Fragment {
                    origin: first.clone(),
                    target: alias.clone(),
                    slope: BigRational::from_integer(1.into()),
                });
            }
        }
    }

    pub(crate) fn equivalent_units(&self, units: Vec<Interval>) -> BTreeSet<UnitKey> {
        self.positions(units).0
    }

    pub(crate) fn identity_component(&self, unit: Interval) -> (BTreeSet<UnitKey>, bool) {
        self.positions(vec![unit])
    }

    fn positions(&self, mut pending: Vec<Interval>) -> (BTreeSet<UnitKey>, bool) {
        let mut seen = BTreeSet::new();
        let mut scopes = BTreeSet::new();
        let mut conflicting = false;
        while let Some(interval) = pending.pop() {
            let node = (interval.domain.clone(), interval.lower.clone());
            if seen.insert(node.clone()) {
                if position_scope(&node.0).is_some_and(|scope| !scopes.insert(scope)) {
                    conflicting = true;
                    continue;
                }
                let cost = 1
                    + self.unit_equivalences.get(&node).map_or(0, Vec::len)
                    + self.range_equivalences.get(&node.0).map_or(0, Vec::len);
                if self
                    .traversal
                    .fetch_add(cost, Ordering::Relaxed)
                    .saturating_add(cost)
                    > MAX_WORK
                {
                    return (BTreeSet::new(), false);
                }
                pending.extend(
                    self.unit_equivalences
                        .get(&node)
                        .into_iter()
                        .flatten()
                        .cloned(),
                );
                pending.extend(
                    self.range_equivalences
                        .get(&node.0)
                        .into_iter()
                        .flatten()
                        .filter_map(|(origin, target)| {
                            if !origin.contains(&interval) {
                                return None;
                            }
                            let lower = &target.lower + (&interval.lower - &origin.lower);
                            lower.is_integer().then(|| Interval {
                                domain: target.domain.clone(),
                                upper: interval
                                    .upper
                                    .as_ref()
                                    .map(|end| &lower + (end - &interval.lower)),
                                lower,
                            })
                        }),
                );
            }
        }
        (seen, conflicting)
    }

    pub(crate) fn checked(&self) -> Result<(), Incomplete> {
        if self.traversal.load(Ordering::Relaxed) > MAX_WORK {
            Err(Incomplete)
        } else {
            Ok(())
        }
    }

    pub(crate) fn propagate(
        &self,
        coverage: &mut Coverage,
        negative: bool,
        collective: bool,
    ) -> Result<(), Incomplete> {
        self.checked()?;
        let fragments = if negative {
            &self.negative_fragments
        } else {
            &self.fragments
        };
        let mut changed_at = BTreeMap::new();
        for iteration in 1..=128 {
            let mut changed = false;
            // An input may change earlier in this pass or after we visited it in the last one.
            let dirty = |last: Option<&usize>| last.copied().unwrap_or(0) + 1 >= iteration;
            for fragment in fragments {
                coverage.spend(1)?;
                if !dirty(changed_at.get(&fragment.origin.domain)) {
                    continue;
                }
                coverage.spend(coverage.span_count(&fragment.origin.domain))?;
                for span in coverage.intersections(&fragment.origin) {
                    let lower = fragment.map(&span.lower);
                    let upper = span.upper.as_ref().map(|end| fragment.map(end));
                    if coverage.add(&fragment.target.domain, lower, upper, span.contributors)? {
                        changed_at.insert(&fragment.target.domain, iteration);
                        changed = true;
                    }
                }
            }
            for (origins, targets) in self.collectives.iter().filter(|_| collective && !negative) {
                coverage.spend(1 + origins.len())?;
                if !origins
                    .iter()
                    .any(|origin| dirty(changed_at.get(&origin.domain)))
                {
                    continue;
                }
                coverage.spend(
                    origins
                        .iter()
                        .map(|i| coverage.span_count(&i.domain))
                        .sum::<usize>(),
                )?;
                let contributors = origins
                    .iter()
                    .map(|origin| coverage.full(origin))
                    .collect::<Option<Vec<_>>>();
                if let Some(contributors) = contributors {
                    let contributors: BTreeSet<_> = contributors.into_iter().flatten().collect();
                    for target in targets {
                        if coverage.add(
                            &target.domain,
                            target.lower.clone(),
                            target.upper.clone(),
                            contributors.clone(),
                        )? {
                            changed_at.insert(&target.domain, iteration);
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                tracing::trace!(
                    iteration,
                    negative,
                    collective,
                    work = coverage.work,
                    spans = coverage.spans.values().map(Vec::len).sum::<usize>(),
                    "coverage settled"
                );
                return Ok(());
            }
        }
        Err(Incomplete)
    }
}

impl Issues {
    pub(crate) fn propagate(&mut self, graph: &Graph) -> Result<(), Incomplete> {
        if self.conflicts.is_empty() && self.fallback.is_empty() {
            return Ok(());
        }
        let mut paths = BTreeMap::<&Domain, BTreeSet<&Domain>>::new();
        let mut work = 0usize;
        for fragment in &graph.fragments {
            paths
                .entry(&fragment.origin.domain)
                .or_default()
                .insert(&fragment.target.domain);
        }
        for (origins, targets) in &graph.collectives {
            work = work.saturating_add(origins.len().saturating_mul(targets.len()));
            if work > MAX_WORK {
                return Err(Incomplete);
            }
            for origin in origins {
                paths
                    .entry(&origin.domain)
                    .or_default()
                    .extend(targets.iter().map(|target| &target.domain));
            }
        }
        for affected in [&mut self.conflicts, &mut self.fallback] {
            let mut pending = affected.iter().cloned().collect::<Vec<_>>();
            while let Some(domain) = pending.pop() {
                for &target in paths.get(&domain).into_iter().flatten() {
                    if affected.insert(target.clone()) {
                        pending.push(target.clone());
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn check(&self, item: &Item) -> (bool, bool) {
        if self.conflicts.is_empty() && self.fallback.is_empty() {
            return (false, false);
        }
        let mut conflict = false;
        let mut fallback = false;
        for unit in item_units(item)
            .into_iter()
            .chain(item.counters().filter_map(|counter| counter.interval(1)))
        {
            conflict |= self.conflicts.contains(&unit.domain);
            fallback |= self.fallback.contains(&unit.domain);
        }
        (conflict, fallback)
    }
}

fn position_scope(domain: &Domain) -> Option<Domain> {
    match domain {
        Domain::Axis { .. } => Some(domain.clone()),
        Domain::Point { root, target, at } if at.contains_key(target) => {
            let mut at = at.clone();
            at.remove(target);
            Some(Domain::Point {
                root: root.clone(),
                target: target.clone(),
                at,
            })
        }
        _ => None,
    }
}
