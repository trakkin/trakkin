use std::collections::{BTreeMap, BTreeSet};

use num_rational::BigRational;
use trakkin_mappings_language::{
    Alignment, Domain, Fragment, Interval, Meaning, Polarity, Relation, compare_upper_bounds,
    exact_coordinate, parse_selection,
};
use uuid::Uuid;

use super::Contributor;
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
    pub contributors: BTreeSet<Contributor>,
}

#[derive(Default)]
pub(super) struct Coverage(BTreeMap<Domain, Vec<Span>>, usize);

#[derive(Clone, Copy, Debug)]
pub(super) struct Incomplete;

#[derive(Default)]
pub(super) struct Graph {
    fragments: Vec<Fragment>,
    collectives: Vec<(Vec<Interval>, Vec<Interval>)>,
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
                for fragment in fragments {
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

    pub(super) fn propagate(&self, coverage: &mut Coverage) -> Result<(), Incomplete> {
        for iteration in 1..=128 {
            let mut changed = false;
            for fragment in &self.fragments {
                coverage.spend(1 + coverage.0.get(&fragment.origin.domain).map_or(0, Vec::len))?;
                for span in coverage.intersections(&fragment.origin) {
                    let lower = fragment.map(&span.lower);
                    let upper = span.upper.as_ref().map(|end| fragment.map(end));
                    changed |=
                        coverage.add(&fragment.target.domain, lower, upper, span.contributors)?;
                }
            }
            for (origins, targets) in &self.collectives {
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
        if value.value != Value::Flag(true) {
            return Ok(());
        }
        let mut units = item_units(item);
        units.extend(completion_units(item));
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

    pub(super) fn observe(&mut self, item: &Item, source: Uuid) -> Result<(), Incomplete> {
        let Some(state) = item.state.as_ref().filter(|state| state.tracked) else {
            return Ok(());
        };
        for value in &state.fields {
            let intervals: Vec<_> = match (&value.field, &value.value) {
                (Field::Completed, Value::Flag(true)) => item_units(item),
                (Field::Progress { axis: field }, Value::Count(count)) if *count > 0 => item
                    .counters()
                    .filter(|counter| counter.field == *field)
                    .filter_map(|counter| counter.interval(*count))
                    .collect(),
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

    pub(super) fn references(&self) -> impl Iterator<Item = &str> {
        self.0
            .keys()
            .filter(|domain| match domain {
                Domain::Id(_) => true,
                Domain::Axis {
                    target, axis, at, ..
                } => target == axis && at.is_empty(),
                Domain::Point { .. } => false,
            })
            .map(|domain| domain.root().as_str())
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

    pub(super) fn progress(&self, item: &Item, counter: &ProgressCounter) -> Option<Measurement> {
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
        let mut end = interval.lower.clone();
        let mut contributors = BTreeSet::new();
        for span in spans {
            if span.lower > end {
                break;
            }
            end = end.max(span.upper?);
            contributors.extend(span.contributors);
        }
        let scale = BigRational::from_integer(counter.ticks_per_unit.get().into());
        let ticks = ((end - &interval.lower) * scale).floor();
        let count = u32::try_from(ticks.to_integer()).ok()?;
        (count > 0).then_some(Measurement {
            count,
            contributors,
        })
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

fn address_unit(address: &ContentAddress) -> Option<Interval> {
    match address {
        ContentAddress::Reference { reference } => whole(reference),
        ContentAddress::Selection { selection } => {
            exact_coordinate(&parse_selection(selection).ok()?).ok()
        }
        ContentAddress::Counter(_) => None,
    }
}

fn item_units(item: &Item) -> Vec<Interval> {
    item.addresses.iter().filter_map(address_unit).collect()
}

fn completion_units(item: &Item) -> Vec<Interval> {
    let counted = item
        .counters()
        .filter_map(|counter| {
            let extent = item.extents.iter().find(|extent| {
                extent.axis == counter.field && extent.complete && extent.count > 0
            })?;
            counter.interval(extent.count)
        })
        .collect::<Vec<_>>();
    if counted.is_empty() {
        item_units(item)
    } else {
        counted
    }
}

fn whole(reference: &str) -> Option<Interval> {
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

    fn domain(&self) -> Option<Domain> {
        let axis: trakkin_mappings_language::Identifier = self.axis.parse().ok()?;
        Some(Domain::Axis {
            root: self.reference.parse().ok()?,
            target: axis.clone(),
            axis,
            at: BTreeMap::new(),
        })
    }

    fn interval(&self, ticks: u32) -> Option<Interval> {
        Some(Interval {
            domain: self.domain()?,
            lower: BigRational::from_integer(1.into()),
            upper: Some(self.boundary(ticks)),
        })
    }
}
