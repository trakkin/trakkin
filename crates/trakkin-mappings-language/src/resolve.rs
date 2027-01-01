use std::collections::{BTreeMap, BTreeSet};

use num_rational::BigRational;

use crate::{
    Alignment, Domain, Fragment, Interval, Meaning, Polarity, Relation, compare_upper_bounds,
    contradicts,
    meaning::{integer, interval_order},
};

#[derive(Debug, thiserror::Error)]
#[error("mapping component exceeds its resolution budget")]
pub struct ResolutionLimit;

#[derive(Debug)]
pub struct Resolution {
    pub effective: Vec<Option<Meaning>>,
    pub disputed: BTreeSet<usize>,
}

struct Budget(usize);

#[derive(Clone, Copy)]
struct Edge {
    assertion: usize,
    reverse: bool,
}

#[derive(Clone)]
struct Step {
    edge: Edge,
    offset: BigRational,
    part: Fragment,
}

struct Path {
    denied: Fragment,
    steps: Vec<Step>,
}

struct Network {
    priorities: Vec<i64>,
    edges: BTreeMap<Domain, Vec<Edge>>,
    result: Resolution,
    budget: Budget,
}

impl Fragment {
    pub fn is_translation(&self) -> bool {
        self.slope == integer(1)
            && [&self.origin, &self.target].iter().all(|side| {
                side.lower.is_integer() && side.upper.as_ref().is_none_or(BigRational::is_integer)
            })
    }

    fn is_address(&self) -> bool {
        self.origin.domain.root().namespace() == self.target.domain.root().namespace()
            && (matches!(self.origin.domain, Domain::Id(_))
                != matches!(self.target.domain, Domain::Id(_)))
    }

    fn restrict(&self, origin: Interval) -> Self {
        let target = Interval {
            domain: self.target.domain.clone(),
            lower: self.map(&origin.lower),
            upper: origin.upper.as_ref().map(|end| self.map(end)),
        };
        Self {
            origin,
            target,
            slope: self.slope.clone(),
        }
    }
}

impl Meaning {
    pub fn exact(&self) -> bool {
        self.operator.relation == Relation::Eq
            && matches!(
                &self.alignment,
                Alignment::Positional(parts) if parts.iter().all(Fragment::is_translation)
            )
    }

    pub fn is_address_proof(&self) -> bool {
        self.operator.polarity == Polarity::Assert
            && self.exact()
            && matches!(
                &self.alignment,
                Alignment::Positional(parts)
                    if !parts.is_empty() && parts.iter().all(Fragment::is_address)
            )
    }

    fn subtract(&mut self, cut: &Fragment) {
        let Alignment::Positional(parts) = &mut self.alignment else {
            return;
        };
        let mut kept = Vec::new();
        for part in parts.drain(..) {
            if !part.origin.overlaps(&cut.origin)
                || part.target.domain != cut.target.domain
                || part.map(&cut.origin.lower) != cut.target.lower
                || part.slope != cut.slope
            {
                kept.push(part);
                continue;
            }
            if part.origin.lower < cut.origin.lower {
                kept.push(part.restrict(Interval {
                    upper: Some(cut.origin.lower.clone()),
                    ..part.origin.clone()
                }));
            }
            if let Some(end) = &cut.origin.upper
                && part.origin.upper.as_ref().is_none_or(|upper| end < upper)
            {
                kept.push(part.restrict(Interval {
                    lower: end.clone(),
                    ..part.origin.clone()
                }));
            }
        }
        self.left = kept.iter().map(|p| p.origin.clone()).collect();
        self.right = kept.iter().map(|p| p.target.clone()).collect();
        self.right.sort_unstable_by(interval_order);
        *parts = kept;
    }
}

impl Budget {
    fn spend(&mut self, cost: usize) -> Result<(), ResolutionLimit> {
        self.0 = self.0.checked_sub(cost).ok_or(ResolutionLimit)?;
        Ok(())
    }
}

impl Network {
    fn cut(&mut self, index: usize, part: &Fragment) {
        let slot = &mut self.result.effective[index];
        if let Some(meaning) = slot {
            meaning.subtract(part);
            if meaning.left.is_empty() {
                *slot = None;
            }
        }
    }

    fn enforce(&mut self, index: usize) -> Result<(), ResolutionLimit> {
        let priority = self.priorities[index];
        for stronger in [true, false] {
            loop {
                let Some(denial) = self.result.effective[index].clone() else {
                    return Ok(());
                };
                let Alignment::Positional(parts) = &denial.alignment else {
                    break;
                };
                let mut found = None;
                for denied in parts {
                    if let Some(path) = self.path(
                        denied,
                        denial.operator.relation,
                        stronger.then_some(priority),
                    )? {
                        found = Some(path);
                        break;
                    }
                }
                let Some(path) = found else { break };
                if stronger {
                    self.cut(index, &path.denied);
                    continue;
                }
                let conflict_rank = |step: &Step| {
                    (
                        !step.part.is_address(),
                        self.priorities[step.edge.assertion],
                    )
                };
                let weakest = path.steps.iter().map(conflict_rank).max().unwrap();
                let cuts = path
                    .steps
                    .iter()
                    .filter(|step| conflict_rank(step) == weakest)
                    .collect::<Vec<_>>();
                for step in cuts {
                    let assertion = step.edge.assertion;
                    if weakest.1 == priority {
                        self.result.disputed.extend([index, assertion]);
                    }
                    let fragment = step.part.restrict(shift(
                        &path.denied.origin,
                        &step.part.origin.domain,
                        &step.offset,
                    ));
                    self.cut(
                        assertion,
                        &if step.edge.reverse {
                            fragment.reversed()
                        } else {
                            fragment
                        },
                    );
                }
            }
        }
        let Some(denial) = &self.result.effective[index] else {
            return Ok(());
        };
        if !matches!(denial.alignment, Alignment::Collective) {
            return Ok(());
        }
        let mut opponents = Vec::new();
        for edge in self.edges.get(&denial.left[0].domain).into_iter().flatten() {
            self.budget.spend(1)?;
            if self.result.effective[edge.assertion]
                .as_ref()
                .is_some_and(|m| contradicts(m, denial))
            {
                if self.priorities[edge.assertion] < priority {
                    self.result.effective[index] = None;
                    return Ok(());
                }
                opponents.push(edge.assertion);
            }
        }
        for assertion in opponents {
            if self.priorities[assertion] == priority {
                self.result.disputed.extend([index, assertion]);
            }
            self.result.effective[assertion] = None;
        }
        Ok(())
    }

    fn path(
        &mut self,
        denied: &Fragment,
        relation: Relation,
        above: Option<i64>,
    ) -> Result<Option<Path>, ResolutionLimit> {
        let mut pending = vec![(
            denied.origin.clone(),
            denied.origin.domain.clone(),
            integer(0),
            Vec::<Step>::new(),
        )];
        while let Some((origin_window, domain, offset, steps)) = pending.pop() {
            for &edge in self.edges.get(&domain).into_iter().flatten() {
                self.budget.spend(1)?;
                let Some(meaning) = &self.result.effective[edge.assertion] else {
                    continue;
                };
                let Alignment::Positional(parts) = &meaning.alignment else {
                    continue;
                };
                if relation == Relation::Eq && meaning.operator.relation != Relation::Eq {
                    continue;
                }
                self.budget.spend(parts.len())?;
                let exact = meaning.exact() && denied.is_translation();
                if !exact && !steps.is_empty() {
                    continue;
                }
                for part in parts {
                    let part = if edge.reverse {
                        part.reversed()
                    } else {
                        part.clone()
                    };
                    if part.origin.domain != domain {
                        continue;
                    }
                    if !part.is_address()
                        && above.is_some_and(|p| self.priorities[edge.assertion] >= p)
                    {
                        continue;
                    }
                    let bounds = shift(&part.origin, &origin_window.domain, &(-&offset));
                    if !bounds.overlaps(&origin_window) {
                        continue;
                    }
                    let mut overlap = origin_window.clone();
                    overlap.lower = overlap.lower.max(bounds.lower);
                    if compare_upper_bounds(bounds.upper.as_ref(), overlap.upper.as_ref()).is_lt() {
                        overlap.upper = bounds.upper;
                    }
                    let next = &offset + &part.target.lower - &part.origin.lower;
                    let matched = part.target.domain == denied.target.domain
                        && part.slope == denied.slope
                        && part.map(&(&overlap.lower + &offset)) == denied.map(&overlap.lower);
                    if !matched
                        && (!exact
                            || part.target.domain == denied.origin.domain
                            || steps
                                .iter()
                                .any(|s| s.part.target.domain == part.target.domain))
                    {
                        continue;
                    }
                    self.budget.spend(steps.len() + 1)?;
                    let mut path = steps.clone();
                    path.push(Step {
                        edge,
                        offset: offset.clone(),
                        part,
                    });
                    if matched {
                        if above.is_some_and(|p| {
                            path.iter().all(|s| s.part.is_address())
                                && path.iter().any(|s| self.priorities[s.edge.assertion] >= p)
                        }) {
                            continue;
                        }
                        return Ok(Some(Path {
                            denied: denied.restrict(overlap),
                            steps: path,
                        }));
                    }
                    pending.push((
                        overlap,
                        path.last().unwrap().part.target.domain.clone(),
                        next,
                        path,
                    ));
                }
            }
        }
        Ok(None)
    }
}

pub fn resolve(
    assertions: impl IntoIterator<Item = (i64, Meaning)>,
    work: usize,
) -> Result<Resolution, ResolutionLimit> {
    let (priorities, effective): (Vec<_>, Vec<_>) = assertions
        .into_iter()
        .map(|(priority, meaning)| (priority, Some(meaning)))
        .unzip();
    let mut network = Network {
        priorities,
        edges: BTreeMap::new(),
        budget: Budget(work),
        result: Resolution {
            effective,
            disputed: BTreeSet::new(),
        },
    };
    let mut denials = Vec::new();
    for (assertion, meaning) in network.result.effective.iter().enumerate() {
        let meaning = meaning.as_ref().unwrap();
        if meaning.operator.polarity == Polarity::Reject {
            denials.push(assertion);
            continue;
        }
        for (reverse, side) in [(false, &meaning.left), (true, &meaning.right)] {
            if reverse && meaning.operator.relation != Relation::Eq {
                continue;
            }
            for domain in side
                .iter()
                .map(|unit| &unit.domain)
                .collect::<BTreeSet<_>>()
            {
                network
                    .edges
                    .entry(domain.clone())
                    .or_default()
                    .push(Edge { assertion, reverse });
            }
        }
    }
    denials.sort_by_key(|&i| network.priorities[i]);
    for denial in denials {
        network.enforce(denial)?;
    }
    Ok(network.result)
}

fn shift(interval: &Interval, domain: &Domain, offset: &BigRational) -> Interval {
    Interval {
        domain: domain.clone(),
        lower: &interval.lower + offset,
        upper: interval.upper.as_ref().map(|v| v + offset),
    }
}
