mod graph;

pub(super) use graph::Graph;

use std::collections::{BTreeMap, BTreeSet};

use num_rational::BigRational;
use trakkin_mappings_language::{
    Domain, Interval, compare_upper_bounds, exact_coordinate, parse_selection,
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
pub(super) struct Coverage {
    spans: BTreeMap<Domain, Vec<Span>>,
    work: usize,
}

#[derive(Default)]
pub(super) struct Issues {
    conflicts: BTreeSet<Domain>,
    fallback: BTreeSet<Domain>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Incomplete;

pub(super) type UnitKey = (Domain, BigRational);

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

impl Coverage {
    fn span_count(&self, domain: &Domain) -> usize {
        self.spans.get(domain).map_or(0, Vec::len)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    fn spend(&mut self, cost: usize) -> Result<(), Incomplete> {
        self.work = self.work.saturating_add(cost);
        if self.work > MAX_WORK {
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
            .spans
            .keys()
            .chain(uncovered.spans.keys())
            .collect::<BTreeSet<_>>()
        {
            let covered = self.spans.get(domain).map_or(&[][..], Vec::as_slice);
            let uncovered = uncovered.spans.get(domain).map_or(&[][..], Vec::as_slice);
            if resolver == Resolver::Union && (covered.is_empty() || uncovered.is_empty()) {
                if !covered.is_empty() {
                    positive.spans.insert(domain.clone(), covered.to_vec());
                }
                if !uncovered.is_empty() {
                    negative.spans.insert(domain.clone(), uncovered.to_vec());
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
                        &mut positive.spans
                    } else {
                        &mut negative.spans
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
        self.spans.iter().filter_map(move |(domain, spans)| {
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
                self.spans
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
            .spans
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
            .chain(completion_counters(item))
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
        self.spend(1 + self.span_count(domain) + contributors.len())?;
        if !before_end(&lower, upper.as_ref())
            || contributors.len() > MAX_CONTRIBUTORS
            || lower.numer().bits().max(lower.denom().bits()) > 512
            || upper
                .as_ref()
                .is_some_and(|end| end.numer().bits().max(end.denom().bits()) > 512)
        {
            return Err(Incomplete);
        }
        let spans = self.spans.entry(domain.clone()).or_default();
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
        self.spans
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

fn before_end(point: &BigRational, end: Option<&BigRational>) -> bool {
    end.is_none_or(|end| point < end)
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut coverage = Coverage::default();
        coverage.spend(MAX_WORK).unwrap();
        assert!(
            coverage
                .add(&interval.domain, interval.lower, None, BTreeSet::new())
                .is_err()
        );
    }
}
