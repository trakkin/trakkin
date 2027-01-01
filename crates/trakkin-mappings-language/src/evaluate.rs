use num_bigint::BigInt;
use num_rational::BigRational;

use crate::{
    Alignment, Code, Composition, Coordinates, Diagnostic, Domain, Expression, Fragment, Interval,
    Meaning, NativeRef, Operator, Polarity, Predicate, Record, Relation, Selection, Span,
    Statement, Value,
    canonical::common_weight,
    meaning::{integer, interval_order, normalize_fragments},
};

const MAX_INTERVALS: usize = 200_000;
const MAX_ENDPOINT_BITS: u64 = 512;

pub struct EvaluationBudget {
    work: usize,
    intervals: usize,
}

struct Unit {
    interval: Interval,
    count: Option<BigInt>,
    weight: BigInt,
}

struct ResolvedExpression {
    ordered: bool,
    coverage: Vec<Interval>,
    units: Vec<Unit>,
}

impl EvaluationBudget {
    pub fn bounded(work: usize, intervals: usize) -> Self {
        Self { work, intervals }
    }

    fn spend(&mut self, work: usize, intervals: usize, span: &Span) -> Result<(), Diagnostic> {
        let limit = || {
            Diagnostic::error(
                Code::Limit,
                span.clone(),
                "This mapping is too large to evaluate.",
            )
        };
        self.work = self.work.checked_sub(work).ok_or_else(limit)?;
        self.intervals = self.intervals.checked_sub(intervals).ok_or_else(limit)?;
        Ok(())
    }
}

impl Default for EvaluationBudget {
    fn default() -> Self {
        Self::bounded(1_000_000, MAX_INTERVALS * 3)
    }
}

impl Unit {
    fn extent(&self) -> Option<BigInt> {
        self.count.as_ref().map(|count| count * &self.weight)
    }

    fn scale(&self) -> BigRational {
        match &self.interval.upper {
            Some(upper) => {
                (upper - &self.interval.lower) / integer(self.extent().expect("finite interval"))
            }
            None => integer(1) / integer(self.weight.clone()),
        }
    }
}

pub fn evaluate(record: &Record, budget: &mut EvaluationBudget) -> Result<Meaning, Diagnostic> {
    record.check_rationale()?;
    let Statement {
        left,
        operator,
        right,
    } = record.statement();
    let divisor = common_weight(left, right);
    let left = expression(left, divisor, budget)?;
    let right = expression(right, divisor, budget)?;
    let alignment = if left.ordered && right.ordered {
        Alignment::Positional(align(
            &left.units,
            &right.units,
            &record.statement_span,
            budget,
        )?)
    } else {
        if left
            .units
            .iter()
            .chain(&right.units)
            .any(|unit| unit.weight != BigInt::from(1))
        {
            return Err(Diagnostic::error(
                Code::Weight,
                record.statement_span(),
                "All selections need the same weight if their order doesn't matter.",
            ));
        }
        Alignment::Collective
    };
    Ok(Meaning {
        operator: *operator,
        left: left.coverage,
        right: right.coverage,
        alignment,
    })
}

pub fn address_equivalence(
    reference: NativeRef,
    selection: &Selection,
    budget: &mut EvaluationBudget,
) -> Result<Meaning, Diagnostic> {
    if selection.weight != 1 {
        return Err(Diagnostic::error(
            Code::Weight,
            selection.span.clone(),
            "A content address can't have a weight.",
        ));
    }
    let right = expression(
        &Expression {
            span: selection.span.clone(),
            composition: Composition::Single,
            selections: vec![selection.clone()],
        },
        1,
        budget,
    )?;
    let interval = Interval::native(reference);
    let alignment = if right.ordered && right.units.iter().all(|unit| unit.count.is_some()) {
        let extent = right.units.iter().filter_map(Unit::extent).sum::<BigInt>();
        Alignment::Positional(align(
            &[Unit {
                interval: interval.clone(),
                count: Some(1.into()),
                weight: extent,
            }],
            &right.units,
            &selection.span,
            budget,
        )?)
    } else {
        Alignment::Collective
    };
    Ok(Meaning {
        operator: Operator {
            relation: Relation::Eq,
            polarity: Polarity::Assert,
        },
        left: vec![interval],
        right: right.coverage,
        alignment,
    })
}

pub fn exact_coordinate(selection: &Selection) -> Result<Interval, Diagnostic> {
    if selection.slice.is_none()
        && selection.weight == 1
        && selection.selector.as_ref().is_some_and(|selector| {
            selector
                .predicates
                .values()
                .all(|predicate| matches!(predicate.value, Value::Scalar(_)))
        })
    {
        let (mut intervals, _) = selection_intervals(selection, &mut EvaluationBudget::default())?;
        return Ok(intervals.pop().expect("exact coordinate"));
    }
    Err(Diagnostic::error(
        Code::Extent,
        selection.span.clone(),
        "A content address must name one exact position.",
    ))
}

fn expression(
    expr: &Expression,
    divisor: u64,
    budget: &mut EvaluationBudget,
) -> Result<ResolvedExpression, Diagnostic> {
    let mut ordered = expr.composition != Composition::Collective;
    let mut units = Vec::new();
    for selection in &expr.selections {
        let (intervals, ordered_selection) = selection_intervals(selection, budget)?;
        if intervals.is_empty() {
            return Err(Diagnostic::error(
                Code::Empty,
                selection.span.clone(),
                "A selection needs at least one position.",
            ));
        }
        if expr.composition == Composition::Ordered && !ordered_selection {
            return Err(Diagnostic::error(
                Code::Extent,
                selection.span.clone(),
                "An ordered side can't select from several unordered sets.",
            ));
        }
        ordered &= ordered_selection;
        if units.len() + intervals.len() > MAX_INTERVALS {
            return Err(Diagnostic::error(
                Code::Limit,
                expr.span.clone(),
                "This mapping selects too many ranges.",
            ));
        }
        if selection.slice.is_some() && intervals.len() != 1 {
            return Err(Diagnostic::error(
                Code::Slice,
                selection.span.clone(),
                "A slice needs exactly one position.",
            ));
        }
        for mut interval in intervals {
            let count = interval.width().map(|width| width.to_integer());
            if let Some((lower, upper)) = &selection.slice {
                if lower < &integer(0) || lower >= upper || upper > &integer(1) {
                    return Err(Diagnostic::error(
                        Code::Slice,
                        selection.span.clone(),
                        "A slice must start before it ends, both between 0 and 1.",
                    ));
                }
                if count.as_ref() != Some(&BigInt::from(1)) {
                    return Err(Diagnostic::error(
                        Code::Slice,
                        selection.span.clone(),
                        "A slice needs exactly one position.",
                    ));
                }
                interval.upper = Some(&interval.lower + upper);
                interval.lower += lower;
            }
            units.push(Unit {
                interval,
                count,
                weight: (selection.weight / divisor).into(),
            });
        }
    }
    if ordered && units.iter().rev().skip(1).any(|unit| unit.count.is_none()) {
        return Err(Diagnostic::error(
            Code::Extent,
            expr.span.clone(),
            "An open range must be the last selection of its side.",
        ));
    }
    let coverage = normalize_coverage(
        units.iter().map(|unit| unit.interval.clone()).collect(),
        &expr.span,
    )?;
    Ok(ResolvedExpression {
        ordered,
        coverage,
        units,
    })
}

fn selection_intervals(
    selection: &Selection,
    budget: &mut EvaluationBudget,
) -> Result<(Vec<Interval>, bool), Diagnostic> {
    let Some(selector) = &selection.selector else {
        budget.spend(1, 1, &selection.span)?;
        return Ok((vec![Interval::native(selection.root.clone())], true));
    };
    let error = |code, message| Diagnostic::error(code, selection.span.clone(), message);
    if selector.predicates.is_empty() {
        return Err(error(
            Code::Extent,
            "Add at least one field to the selector.",
        ));
    }
    let mut ranges = selector
        .predicates
        .iter()
        .filter(|(_, p)| matches!(p.value, Value::Range { .. }));
    let range = ranges.next();
    if ranges.next().is_some() {
        return Err(error(Code::Predicate, "Only one field can have a range."));
    }
    let axis = range.or_else(|| {
        selector
            .predicates
            .get_key_value(&selector.target)
            .filter(|(_, p)| match &p.value {
                Value::Scalar(value) => ordinal(value).is_some(),
                Value::Set(values) => values.iter().all(|value| ordinal(value).is_some()),
                Value::Range { .. } => unreachable!(),
            })
    });
    let fixed: Vec<_> = selector
        .predicates
        .iter()
        .filter(|(name, _)| axis.is_none_or(|(axis, _)| *name != axis))
        .collect();
    let values = |p: &Predicate| match &p.value {
        Value::Set(values) => values.len(),
        _ => 1,
    };
    let lanes = fixed
        .iter()
        .try_fold(1_usize, |count, (_, p)| count.checked_mul(values(p)))
        .ok_or_else(|| error(Code::Limit, "These sets select too many positions."))?;
    let count = lanes
        .checked_mul(axis.map_or(1, |(_, p)| values(p)))
        .filter(|count| *count <= MAX_INTERVALS)
        .ok_or_else(|| error(Code::Limit, "These sets select too many positions."))?;
    budget.spend(count * selector.predicates.len(), count, &selection.span)?;
    let mut coordinates = vec![Coordinates::new()];
    for (name, predicate) in fixed {
        let entries = match &predicate.value {
            Value::Scalar(value) => std::slice::from_ref(value),
            Value::Set(values) => values.as_slice(),
            Value::Range { .. } => unreachable!(),
        };
        coordinates = coordinates
            .into_iter()
            .flat_map(|at| {
                entries.iter().map(move |value| {
                    let mut at = at.clone();
                    at.insert(name.clone(), value.clone());
                    at
                })
            })
            .collect();
    }
    let mut intervals = Vec::with_capacity(count);
    if let Some((axis, predicate)) = axis {
        let integer_bound = |value: &str| {
            let value = ordinal(value).ok_or_else(|| {
                error(
                    Code::Predicate,
                    "Expected a whole number without leading zeros.",
                )
            })?;
            if value.bits() >= MAX_ENDPOINT_BITS {
                return Err(error(Code::Limit, "This number is too large."));
            }
            Ok(value)
        };
        let bounds = match &predicate.value {
            Value::Scalar(value) => {
                let start = integer_bound(value)?;
                vec![(start.clone(), Some(start + 1))]
            }
            Value::Set(values) => {
                let mut values = values
                    .iter()
                    .map(|value| integer_bound(value))
                    .collect::<Result<Vec<_>, _>>()?;
                values.sort_unstable();
                values
                    .into_iter()
                    .map(|start| (start.clone(), Some(start + 1)))
                    .collect()
            }
            Value::Range { lower, upper } => {
                let lower = integer_bound(lower)?;
                let upper = upper.as_deref().map(integer_bound).transpose()?;
                if upper.as_ref().is_some_and(|upper| upper < &lower) {
                    return Err(error(Code::Predicate, "The range ends before it starts."));
                }
                vec![(lower, upper.map(|upper| upper + 1))]
            }
        };
        for at in coordinates {
            let domain = Domain::Axis {
                root: selection.root.clone(),
                target: selector.target.clone(),
                axis: axis.clone(),
                at,
            };
            intervals.extend(bounds.iter().map(|(lower, upper)| Interval {
                domain: domain.clone(),
                lower: integer(lower.clone()),
                upper: upper.clone().map(integer),
            }));
        }
    } else {
        intervals.extend(coordinates.into_iter().map(|at| Interval {
            domain: Domain::Point {
                root: selection.root.clone(),
                target: selector.target.clone(),
                at,
            },
            lower: integer(0),
            upper: Some(integer(1)),
        }));
    }
    Ok((intervals, lanes == 1))
}

fn normalize_coverage(
    mut intervals: Vec<Interval>,
    span: &Span,
) -> Result<Vec<Interval>, Diagnostic> {
    intervals.sort_unstable_by(interval_order);
    let mut coverage: Vec<Interval> = Vec::new();
    for interval in intervals {
        if let Some(previous) = coverage.last_mut()
            && previous.domain == interval.domain
        {
            if previous.overlaps(&interval) {
                return Err(Diagnostic::error(
                    Code::Overlap,
                    span.clone(),
                    "One side selects the same content twice.",
                ));
            }
            if previous.upper.as_ref() == Some(&interval.lower) {
                previous.upper = interval.upper;
                continue;
            }
        }
        coverage.push(interval);
    }
    Ok(coverage)
}

fn align(
    left: &[Unit],
    right: &[Unit],
    span: &Span,
    budget: &mut EvaluationBudget,
) -> Result<Vec<Fragment>, Diagnostic> {
    let extent = |units: &[Unit]| units.iter().map(Unit::extent).sum::<Option<BigInt>>();
    let (left_extent, right_extent) = (extent(left), extent(right));
    if left_extent != right_extent {
        let print =
            |extent: Option<BigInt>| extent.map_or_else(|| "open".into(), |n| n.to_string());
        return Err(Diagnostic::error(
            Code::Extent,
            span.clone(),
            format!(
                "The sides have different lengths: {} and {}.",
                print(left_extent),
                print(right_extent)
            ),
        ));
    }
    let (mut l, mut r) = (0, 0);
    let (mut left_used, mut right_used) = (BigInt::from(0), BigInt::from(0));
    let mut fragments = Vec::new();
    while let (Some(a), Some(b)) = (left.get(l), right.get(r)) {
        if fragments.len() >= MAX_INTERVALS {
            return Err(Diagnostic::error(
                Code::Limit,
                span.clone(),
                "This mapping has too many parts.",
            ));
        }
        let a_left = a.extent().map(|n| n - &left_used);
        let b_left = b.extent().map(|n| n - &right_used);
        let length = match (&a_left, &b_left) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(n), None) | (None, Some(n)) => Some(n),
            (None, None) => None,
        };
        budget.spend(1, 1, span)?;
        let segment = |unit: &Unit, scale: &BigRational, used: &BigInt| -> Result<_, Diagnostic> {
            let point = |offset: BigInt| {
                let value = &unit.interval.lower + scale * integer(offset);
                if value.numer().bits().max(value.denom().bits()) > MAX_ENDPOINT_BITS {
                    return Err(Diagnostic::error(
                        Code::Limit,
                        span.clone(),
                        "The weights or slices of this mapping are too fine.",
                    ));
                }
                Ok(value)
            };
            Ok(Interval {
                domain: unit.interval.domain.clone(),
                lower: point(used.clone())?,
                upper: length.map(|len| point(used + len)).transpose()?,
            })
        };
        let a_scale = a.scale();
        let b_scale = b.scale();
        fragments.push(Fragment {
            origin: segment(a, &a_scale, &left_used)?,
            target: segment(b, &b_scale, &right_used)?,
            slope: b_scale / a_scale,
        });
        let Some(length) = length else {
            break;
        };
        if a_left.as_ref() == Some(length) {
            l += 1;
            left_used = 0.into();
        } else {
            left_used += length;
        }
        if b_left.as_ref() == Some(length) {
            r += 1;
            right_used = 0.into();
        } else {
            right_used += length;
        }
    }
    Ok(normalize_fragments(fragments))
}

fn ordinal(value: &str) -> Option<BigInt> {
    let number: BigInt = value.parse().ok()?;
    (number.to_string() == value).then_some(number)
}
