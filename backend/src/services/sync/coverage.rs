use std::collections::{BTreeMap, BTreeSet};

use num_rational::BigRational;
use trakkin_mappings_language::{
    Alignment, Domain, Fragment, Interval, Meaning, Polarity, Relation, compare_upper_bounds,
    exact_coordinate, parse_selection,
};
use uuid::Uuid;

use super::{Contributor, ProgressCounting, Resolver};
use crate::models::catalog::{ContentAddress, Field, Item, ItemValue as Value, ProgressCounter};

const MAX_WORK: usize = 10_000_000;
const MAX_CONTRIBUTORS: usize = 100_000;

#[derive(Clone)]
struct Span {
    lower: BigRational,
    upper: Option<BigRational>,
    contributors: BTreeSet<Contributor>,
}

pub(super) struct Measurement {
    pub count: u32,
    pub prefix: u32,
    pub highest: u32,
    pub contributors: BTreeSet<Contributor>,
}

#[derive(Default)]
pub(super) struct Coverage(BTreeMap<Domain, Vec<Span>>, usize);

#[derive(Default)]
pub(super) struct Issues {
    conflicts: BTreeSet<Domain>,
    fallback: BTreeSet<Domain>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Incomplete;

pub(super) type UnitKey = (Domain, BigRational);

#[derive(Default)]
pub(super) struct Graph {
    traversal: std::sync::atomic::AtomicUsize,
    fragments: Vec<Fragment>,
    collectives: Vec<(Vec<Interval>, Vec<Interval>)>,
    negative_fragments: Vec<Fragment>,
    unit_equivalences: BTreeMap<(Domain, BigRational), Vec<Interval>>,
    range_equivalences: BTreeMap<Domain, Vec<(Interval, Interval)>>,
}

impl Span {
    fn clip(&self, lower: &BigRational, upper: Option<&BigRational>) -> Option<Self> {
        let lower = self.lower.clone().max(lower.clone());
        let upper = if compare_upper_bounds(self.upper.as_ref(), upper).is_le() {
            self.upper.clone()
        } else {
            upper.cloned()
        };
        before_end(&lower, upper.as_ref()).then(|| Self {
            lower,
            upper,
            contributors: self.contributors.clone(),
        })
    }
}

impl Issues {
    pub(super) fn propagate(&mut self, graph: &Graph) -> Result<(), Incomplete> {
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
    pub(super) fn check(&self, item: &Item) -> (bool, bool) {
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

impl From<Incomplete> for crate::error::ApplicationError {
    fn from(_: Incomplete) -> Self {
        Self::internal(
            "Mapping computation exceeded its work or precision budget; no writes are authorized",
        )
    }
}

impl Graph {
    pub(super) fn mapping(&mut self, meaning: &Meaning) {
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
        if origin.is_whole_position() {
            self.unit_equivalences
                .entry((origin.domain.clone(), origin.lower.clone()))
                .or_default()
                .push(target.clone());
            self.unit_equivalences
                .entry((target.domain.clone(), target.lower.clone()))
                .or_default()
                .push(origin.clone());
            self.negative_fragments
                .extend([fragment.clone(), fragment.reversed()]);
        } else {
            self.negative_fragments
                .extend([fragment.clone(), fragment.reversed()]);
            for (from, to) in [(origin, target), (target, origin)] {
                self.range_equivalences
                    .entry(from.domain.clone())
                    .or_default()
                    .push((from.clone(), to.clone()));
            }
        }
    }

    pub(super) fn check_item(&mut self, item: &Item) {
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

    pub(super) fn equivalent_units(&self, units: Vec<Interval>) -> BTreeSet<UnitKey> {
        self.positions(units)
    }

    pub(super) fn identity_component(&self, unit: Interval) -> (BTreeSet<UnitKey>, bool) {
        let units = self.positions(vec![unit]);
        let mut scopes = BTreeSet::new();
        let conflicting = units
            .iter()
            .filter_map(|(domain, _)| position_scope(domain))
            .any(|scope| !scopes.insert(scope));
        (units, conflicting)
    }

    #[cfg(test)]
    pub(super) fn different_positions(&self, left: Interval, right: Interval) -> bool {
        let left = self.positions(vec![left]);
        let right = self.positions(vec![right]);
        left.iter().any(|unit| {
            position_scope(&unit.0).is_some_and(|scope| {
                right
                    .iter()
                    .any(|other| position_scope(&other.0).as_ref() == Some(&scope))
            }) && !right.contains(unit)
        })
    }

    fn positions(&self, mut pending: Vec<Interval>) -> BTreeSet<(Domain, BigRational)> {
        let mut seen = BTreeSet::new();
        let mut coordinates = BTreeSet::new();
        while let Some(interval) = pending.pop() {
            let node = (interval.domain.clone(), interval.lower.clone());
            if seen.insert(node.clone()) {
                if position_scope(&node.0).is_some_and(|scope| !coordinates.insert(scope)) {
                    continue;
                }
                let cost = 1
                    + self.unit_equivalences.get(&node).map_or(0, Vec::len)
                    + self.range_equivalences.get(&node.0).map_or(0, Vec::len);
                if self
                    .traversal
                    .fetch_add(cost, std::sync::atomic::Ordering::Relaxed)
                    .saturating_add(cost)
                    > MAX_WORK
                {
                    return BTreeSet::new();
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
        seen
    }

    pub(super) fn checked(&self) -> Result<(), Incomplete> {
        if self.traversal.load(std::sync::atomic::Ordering::Relaxed) > MAX_WORK {
            Err(Incomplete)
        } else {
            Ok(())
        }
    }

    pub(super) fn propagate(
        &self,
        coverage: &mut Coverage,
        negative: bool,
        collective: bool,
    ) -> Result<(), Incomplete> {
        self.checked()?;
        for iteration in 1..=128 {
            let mut changed = false;
            let fragments = if negative {
                &self.negative_fragments
            } else {
                &self.fragments
            };
            for fragment in fragments {
                coverage.spend(1 + coverage.0.get(&fragment.origin.domain).map_or(0, Vec::len))?;
                for span in coverage.intersections(&fragment.origin) {
                    let lower = fragment.map(&span.lower);
                    let upper = span.upper.as_ref().map(|end| fragment.map(end));
                    changed |=
                        coverage.add(&fragment.target.domain, lower, upper, span.contributors)?;
                }
            }
            for (origins, targets) in self.collectives.iter().filter(|_| collective && !negative) {
                coverage.spend(
                    1 + origins
                        .iter()
                        .map(|i| coverage.0.get(&i.domain).map_or(0, Vec::len))
                        .sum::<usize>(),
                )?;
                let contributors = origins
                    .iter()
                    .map(|origin| coverage.full(origin))
                    .collect::<Option<Vec<_>>>();
                if let Some(contributors) = contributors {
                    let contributors: BTreeSet<_> = contributors.into_iter().flatten().collect();
                    for target in targets {
                        changed |= coverage.add(
                            &target.domain,
                            target.lower.clone(),
                            target.upper.clone(),
                            contributors.clone(),
                        )?;
                    }
                }
            }
            if !changed {
                tracing::trace!(
                    iteration,
                    negative,
                    collective,
                    work = coverage.1,
                    spans = coverage.0.values().map(Vec::len).sum::<usize>(),
                    "coverage settled"
                );
                return Ok(());
            }
        }
        Err(Incomplete)
    }
}

impl Coverage {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn spend(&mut self, cost: usize) -> Result<(), Incomplete> {
        self.1 = self.1.saturating_add(cost);
        if self.1 > MAX_WORK {
            Err(Incomplete)
        } else {
            Ok(())
        }
    }

    pub(super) fn observe_completion(
        &mut self,
        item: &Item,
        source: Uuid,
        destination: Uuid,
        negative: bool,
    ) -> Result<(), Incomplete> {
        let Some(value) = item
            .state
            .as_ref()
            .filter(|state| state.tracked)
            .and_then(|state| {
                state
                    .fields
                    .iter()
                    .find(|value| value.field == Field::Completed)
            })
        else {
            return Ok(());
        };
        if value.value != Some(Value::Flag(!negative)) {
            return Ok(());
        }
        let mut units = source_units(item, destination);
        if !negative {
            units.extend(completion_counters(item));
        }
        for interval in units {
            self.add(
                &interval.domain,
                interval.lower,
                interval.upper,
                BTreeSet::from([Contributor::observed(source, item, value)]),
            )?;
        }
        Ok(())
    }

    pub(super) fn observe(
        &mut self,
        item: &Item,
        source: Uuid,
        destination: Uuid,
        negative: bool,
    ) -> Result<(), Incomplete> {
        let Some(state) = item.state.as_ref().filter(|state| state.tracked) else {
            return Ok(());
        };
        for value in &state.fields {
            let intervals: Vec<_> = match (&value.field, &value.value) {
                (Field::Completed, Some(Value::Flag(value))) if *value != negative => {
                    source_units(item, destination)
                }
                (Field::Progress { axis: field }, Some(Value::Count(count)))
                    if *count > 0 || negative =>
                {
                    item.counters()
                        .filter(|counter| counter.field == *field)
                        .filter_map(|counter| {
                            let mut span = counter.interval(*count)?;
                            if negative {
                                span.lower = span.upper.take()?;
                            }
                            Some(span)
                        })
                        .collect()
                }
                _ => continue,
            };
            for interval in intervals {
                self.add(
                    &interval.domain,
                    interval.lower,
                    interval.upper,
                    BTreeSet::from([Contributor::observed(source, item, value)]),
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn resolve(
        &self,
        uncovered: &Self,
        sources: &[Uuid],
        resolver: Resolver,
        issues: &mut Issues,
    ) -> Result<(Self, Self), Incomplete> {
        let mut positive = Self::default();
        let mut negative = Self::default();
        for domain in self
            .0
            .keys()
            .chain(uncovered.0.keys())
            .collect::<BTreeSet<_>>()
        {
            let covered = self.0.get(domain).map_or(&[][..], Vec::as_slice);
            let uncovered = uncovered.0.get(domain).map_or(&[][..], Vec::as_slice);
            if resolver == Resolver::Union && (covered.is_empty() || uncovered.is_empty()) {
                if !covered.is_empty() {
                    positive.0.insert(domain.clone(), covered.to_vec());
                }
                if !uncovered.is_empty() {
                    negative.0.insert(domain.clone(), uncovered.to_vec());
                }
                continue;
            }
            let points: Vec<_> = covered
                .iter()
                .chain(uncovered)
                .flat_map(|span| std::iter::once(&span.lower).chain(span.upper.as_ref()))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let cost = covered
                .iter()
                .chain(uncovered)
                .map(|span| span.contributors.len().max(1))
                .fold(0usize, usize::saturating_add);
            positive.spend(points.len().saturating_mul(cost))?;
            for (i, lower) in points.iter().enumerate() {
                let upper = points.get(i + 1).copied();
                let claims = |spans: &[Span]| {
                    spans
                        .iter()
                        .filter(|span| {
                            &span.lower <= *lower
                                && compare_upper_bounds(span.upper.as_ref(), upper).is_ge()
                        })
                        .flat_map(|span| span.contributors.iter().cloned())
                        .collect::<Vec<_>>()
                };
                let yes = claims(covered);
                let no = claims(uncovered);
                if !yes.is_empty() && !no.is_empty() {
                    let positive_sources = yes
                        .iter()
                        .map(|claim| claim.source)
                        .collect::<BTreeSet<_>>();
                    if no
                        .iter()
                        .any(|claim| positive_sources.contains(&claim.source))
                    {
                        issues.conflicts.insert(domain.clone());
                        continue;
                    }
                    if resolver == Resolver::Latest
                        && yes
                            .iter()
                            .chain(&no)
                            .any(|claim| claim.changed_at.is_none())
                    {
                        issues.fallback.insert(domain.clone());
                    }
                }
                let choice = match resolver {
                    Resolver::Union => {
                        if !yes.is_empty() {
                            Some((true, yes))
                        } else if !no.is_empty() {
                            Some((false, no))
                        } else {
                            None
                        }
                    }
                    _ => {
                        let comparable = resolver == Resolver::Latest
                            && yes
                                .iter()
                                .chain(&no)
                                .all(|claim| claim.changed_at.is_some());
                        let priority = |claim: &Contributor| {
                            sources
                                .iter()
                                .position(|source| *source == claim.source)
                                .unwrap_or(usize::MAX)
                        };
                        yes.iter()
                            .map(|claim| (true, claim))
                            .chain(no.iter().map(|claim| (false, claim)))
                            .min_by_key(|(covered, claim)| {
                                (
                                    std::cmp::Reverse(
                                        comparable.then_some(claim.changed_at).flatten(),
                                    ),
                                    priority(claim),
                                    !*covered,
                                )
                            })
                            .map(|(covered, claim)| {
                                (
                                    covered,
                                    (if covered { &yes } else { &no })
                                        .iter()
                                        .filter(|c| c.source == claim.source)
                                        .cloned()
                                        .collect(),
                                )
                            })
                    }
                };
                if let Some((covered, contributors)) = choice {
                    let index = if covered {
                        &mut positive.0
                    } else {
                        &mut negative.0
                    };
                    let contributors = contributors.into_iter().collect();
                    index.entry(domain.clone()).or_default().push(Span {
                        lower: (*lower).clone(),
                        upper: upper.cloned(),
                        contributors,
                    });
                }
            }
        }
        Ok((positive, negative))
    }

    pub(super) fn missing<'a>(
        &'a self,
        tracked: &'a BTreeSet<UnitKey>,
        counters: &'a BTreeSet<Domain>,
    ) -> impl Iterator<Item = &'a str> {
        self.0.iter().filter_map(move |(domain, spans)| {
            if counters.contains(domain) {
                return None;
            }
            spans
                .iter()
                .any(|span| {
                    !tracked.contains(&(domain.clone(), span.lower.clone()))
                        || span.upper.as_ref().is_none_or(|end| {
                            end > &(&span.lower + BigRational::from_integer(1.into()))
                        })
                })
                .then(|| domain.root().as_str())
        })
    }

    pub(super) fn contributors<'a>(
        &'a self,
        item: &'a Item,
    ) -> impl Iterator<Item = &'a Contributor> {
        item_units(item)
            .into_iter()
            .chain(
                item.counters()
                    .filter_map(|counter| counter.interval(u32::MAX)),
            )
            .flat_map(|interval| {
                self.0
                    .get(&interval.domain)
                    .into_iter()
                    .flatten()
                    .filter(move |span| {
                        before_end(&span.lower, interval.upper.as_ref())
                            && before_end(&interval.lower, span.upper.as_ref())
                    })
            })
            .flat_map(|span| &span.contributors)
    }

    pub(super) fn progress(
        &self,
        item: &Item,
        counter: &ProgressCounter,
        counting: ProgressCounting,
    ) -> Option<Measurement> {
        let known = item
            .extents
            .iter()
            .find(|extent| extent.axis == counter.field);
        let extent = known
            .filter(|extent| extent.complete)
            .map_or(u32::MAX, |extent| extent.count);
        let interval = counter.interval(extent)?;
        let observed_end = known.map(|extent| counter.boundary(extent.count));
        let mut spans = self
            .0
            .get(&interval.domain)?
            .iter()
            .filter_map(|span| {
                let upper = if span.upper.is_none() {
                    observed_end.as_ref()?
                } else {
                    interval.upper.as_ref()?
                };
                span.clip(&interval.lower, Some(upper))
            })
            .collect::<Vec<_>>();
        spans.sort_by(|a, b| a.lower.cmp(&b.lower));
        let mut combined: Vec<Span> = Vec::new();
        for span in spans {
            if let Some(last) = combined.last_mut()
                && last.upper.as_ref().is_none_or(|end| end >= &span.lower)
            {
                if compare_upper_bounds(last.upper.as_ref(), span.upper.as_ref()).is_lt() {
                    last.upper = span.upper;
                }
                last.contributors.extend(span.contributors);
            } else {
                combined.push(span);
            }
        }
        let scale = BigRational::from_integer(counter.ticks_per_unit.get().into());
        let ticks = |boundary: BigRational| (boundary - &interval.lower) * &scale;
        let units = combined.into_iter().filter_map(|span| {
            let lower = u32::try_from(ticks(span.lower).ceil().to_integer()).ok()?;
            let upper = u32::try_from(ticks(span.upper?).floor().to_integer()).ok()?;
            (lower < upper).then_some((lower, upper, span.contributors))
        });
        let mut measurement = Measurement {
            count: 0,
            prefix: 0,
            highest: 0,
            contributors: BTreeSet::new(),
        };
        for (lower, upper, sources) in units {
            measurement.highest = upper;
            if lower == 0 {
                measurement.prefix = upper;
            } else if counting == ProgressCounting::Contiguous {
                continue;
            }
            measurement.count = match counting {
                ProgressCounting::Contiguous | ProgressCounting::Highest => upper,
                ProgressCounting::Cumulative => measurement.count.saturating_add(upper - lower),
            };
            measurement.contributors.extend(sources);
        }
        (measurement.highest > 0).then_some(measurement)
    }

    pub(super) fn explicit_zero(&self, counter: &ProgressCounter) -> Option<BTreeSet<Contributor>> {
        let sources = self.full(&counter.interval(1)?)?;
        sources
            .iter()
            .all(|source| {
                source.observation.as_ref().is_some_and(|observation| {
                    matches!(observation.field, Field::Progress { .. })
                        && observation.value == Some(Value::Count(0))
                })
            })
            .then_some(sources)
    }

    pub(super) fn denied(&self, item: &Item) -> Option<BTreeSet<Contributor>> {
        item_units(item)
            .into_iter()
            .chain(completion_units(item))
            .find_map(|interval| self.full(&interval))
    }

    pub(super) fn complete(&self, item: &Item) -> Option<BTreeSet<Contributor>> {
        completion_units(item)
            .into_iter()
            .find_map(|interval| self.full(&interval))
    }

    fn add(
        &mut self,
        domain: &Domain,
        lower: BigRational,
        upper: Option<BigRational>,
        contributors: BTreeSet<Contributor>,
    ) -> Result<bool, Incomplete> {
        self.spend(1 + self.0.get(domain).map_or(0, Vec::len) + contributors.len())?;
        if !before_end(&lower, upper.as_ref())
            || contributors.len() > MAX_CONTRIBUTORS
            || lower.numer().bits().max(lower.denom().bits()) > 512
            || upper
                .as_ref()
                .is_some_and(|end| end.numer().bits().max(end.denom().bits()) > 512)
        {
            return Err(Incomplete);
        }
        let spans = self.0.entry(domain.clone()).or_default();
        if spans.iter().any(|span| {
            span.lower <= lower
                && compare_upper_bounds(span.upper.as_ref(), upper.as_ref()).is_ge()
                && contributors.is_subset(&span.contributors)
        }) {
            return Ok(false);
        }
        spans.retain(|span| {
            span.lower < lower
                || compare_upper_bounds(span.upper.as_ref(), upper.as_ref()).is_gt()
                || !span.contributors.is_subset(&contributors)
        });
        spans.push(Span {
            lower,
            upper,
            contributors,
        });
        Ok(true)
    }

    fn intersections(&self, interval: &Interval) -> Vec<Span> {
        self.0
            .get(&interval.domain)
            .into_iter()
            .flatten()
            .filter_map(|span| span.clip(&interval.lower, interval.upper.as_ref()))
            .collect()
    }

    fn full(&self, interval: &Interval) -> Option<BTreeSet<Contributor>> {
        let mut spans = self.intersections(interval);
        spans.sort_by(|a, b| a.lower.cmp(&b.lower));
        let mut end = Some(interval.lower.clone());
        let mut contributors = BTreeSet::new();
        for span in spans {
            if end.as_ref().is_some_and(|end| &span.lower > end) {
                break;
            }
            if compare_upper_bounds(end.as_ref(), span.upper.as_ref()).is_lt() {
                end = span.upper;
            }
            contributors.extend(span.contributors);
        }
        compare_upper_bounds(end.as_ref(), interval.upper.as_ref())
            .is_ge()
            .then_some(contributors)
    }
}

#[test]
fn oversized_endpoints_and_dense_overlaps_never_look_redundant() {
    let mut coverage = Coverage::default();
    let interval = whole("a://1").unwrap();
    let oversized = BigRational::from_integer("9".repeat(160).parse().unwrap());
    assert!(
        coverage
            .add(&interval.domain, oversized, None, BTreeSet::new())
            .is_err()
    );
    for index in 0..1_000 {
        let lower = BigRational::from_integer(index.into());
        let upper = BigRational::from_integer((index + 1000).into());
        assert!(
            coverage
                .add(&interval.domain, lower, Some(upper), BTreeSet::new())
                .unwrap()
        );
    }
    coverage.1 = MAX_WORK;
    assert!(
        coverage
            .add(&interval.domain, interval.lower, None, BTreeSet::new())
            .is_err()
    );
}

fn before_end(point: &BigRational, end: Option<&BigRational>) -> bool {
    end.is_none_or(|end| point < end)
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

pub(super) fn address_unit(address: &ContentAddress) -> Option<Interval> {
    match address {
        ContentAddress::Reference { reference } => whole(reference),
        ContentAddress::Selection { selection } => {
            exact_coordinate(&parse_selection(selection).ok()?).ok()
        }
        ContentAddress::Counter(_) => None,
    }
}

pub(super) fn item_units(item: &Item) -> Vec<Interval> {
    let anchors = item.anchors.values().collect::<BTreeSet<_>>();
    item.addresses
        .iter()
        .chain(anchors)
        .filter_map(address_unit)
        .collect()
}

// A source can use a different identifier for each destination.
pub(super) fn source_units(item: &Item, destination: Uuid) -> Vec<Interval> {
    if item.blocked.contains(&destination) {
        return Vec::new();
    }
    item.addresses
        .iter()
        .chain(item.anchors.get(&destination))
        .filter_map(address_unit)
        .collect()
}

fn completion_counters(item: &Item) -> Vec<Interval> {
    item.counters()
        .filter_map(|counter| {
            let extent = item.extents.iter().find(|extent| {
                extent.axis == counter.field && extent.complete && extent.count > 0
            })?;
            counter.interval(extent.count)
        })
        .collect()
}

fn completion_units(item: &Item) -> Vec<Interval> {
    let counted = completion_counters(item);
    if counted.is_empty() {
        item_units(item)
    } else {
        counted
    }
}

pub(super) fn whole(reference: &str) -> Option<Interval> {
    Some(Interval::native(reference.parse().ok()?))
}

impl ProgressCounter {
    fn boundary(&self, ticks: u32) -> BigRational {
        let scale = u64::from(self.ticks_per_unit.get());
        let end = (scale + u64::from(ticks)).into();
        if scale == 1 {
            BigRational::from_integer(end)
        } else {
            BigRational::new(end, scale.into())
        }
    }

    pub(super) fn domain(&self) -> Option<Domain> {
        let axis: trakkin_mappings_language::Identifier = self.axis.parse().ok()?;
        Some(Domain::Axis {
            root: self.reference.parse().ok()?,
            target: axis.clone(),
            axis,
            at: BTreeMap::new(),
        })
    }

    pub(super) fn interval(&self, ticks: u32) -> Option<Interval> {
        Some(Interval {
            domain: self.domain()?,
            lower: BigRational::from_integer(1.into()),
            upper: Some(self.boundary(ticks)),
        })
    }
}
