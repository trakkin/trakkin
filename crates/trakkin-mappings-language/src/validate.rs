use std::{
    cmp,
    collections::{BTreeMap, btree_map::Entry},
};

use crate::{
    Alignment, Code, Diagnostic, Digest, Fragment, Interval, Meaning, Polarity, Record, Relation,
    Selection, canonical::assertion_id, compare_upper_bounds, meaning::normalize_fragments,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Comparison {
    Distinct,
    DuplicateMeaning,
    OverlappingCoverage,
    IncompatibleAlignment,
    Contradiction,
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum DuplicateAssertion {
    #[error("duplicate assertion: {0}")]
    Duplicate(Digest),
    #[error("distinct canonical statements have the same digest: {0}")]
    Collision(Digest),
}

impl Record {
    pub fn check_rationale(&self) -> Result<(), Diagnostic> {
        if self.statement().operator.polarity == Polarity::Reject
            && !self
                .metadata()
                .comments
                .iter()
                .any(|comment| comment.chars().any(char::is_alphanumeric))
        {
            return Err(Diagnostic::error(
                Code::Metadata,
                self.span(),
                "Explain in a comment why this mapping is rejected.",
            ));
        }
        Ok(())
    }

    pub fn check_selections(
        &self,
        check: impl Fn(&Selection) -> Result<(), String>,
    ) -> Result<(), Diagnostic> {
        for selection in self.statement.selections() {
            check(selection).map_err(|message| {
                Diagnostic::error(Code::Namespace, selection.span.clone(), message)
            })?;
        }
        Ok(())
    }
}

pub fn compare_meanings(first: &Meaning, second: &Meaning) -> Comparison {
    if contradicts(first, second) {
        return Comparison::Contradiction;
    }
    if first.canonical_json() == second.canonical_json() {
        return Comparison::DuplicateMeaning;
    }
    let compare = |reverse| {
        let (left, right) = if reverse {
            (&second.right, &second.left)
        } else {
            (&second.left, &second.right)
        };
        if first.operator.polarity == Polarity::Assert
            && second.operator.polarity == Polarity::Assert
            && let (Alignment::Positional(a), Alignment::Positional(b)) =
                (&first.alignment, &second.alignment)
        {
            let reversed;
            let b = if reverse {
                reversed = normalize_fragments(b.iter().map(Fragment::reversed).collect());
                &reversed
            } else {
                b
            };
            if overlapping_pairs(
                a,
                b,
                |fragment| &fragment.origin,
                |a, b| {
                    a.target.domain == b.target.domain
                        && (a.map(cmp::max(&a.origin.lower, &b.origin.lower))
                            != b.map(cmp::max(&a.origin.lower, &b.origin.lower))
                            || a.slope != b.slope)
                },
            ) {
                return Comparison::IncompatibleAlignment;
            }
        }
        if overlapping_pairs(&first.left, left, |interval| interval, |_, _| true)
            && overlapping_pairs(&first.right, right, |interval| interval, |_, _| true)
        {
            Comparison::OverlappingCoverage
        } else {
            Comparison::Distinct
        }
    };
    let authored = compare(false);
    if authored == Comparison::IncompatibleAlignment
        || (first.operator.relation != Relation::Eq && second.operator.relation != Relation::Eq)
    {
        return authored;
    }
    match compare(true) {
        Comparison::Distinct => authored,
        reversed => reversed,
    }
}

pub fn contradicts(first: &Meaning, second: &Meaning) -> bool {
    let (assertion, denial) = match (first.operator.polarity, second.operator.polarity) {
        (Polarity::Assert, Polarity::Reject) => (first, second),
        (Polarity::Reject, Polarity::Assert) => (second, first),
        _ => return false,
    };
    if assertion.operator.relation == Relation::Implies && denial.operator.relation == Relation::Eq
    {
        return false;
    }
    entails(assertion, denial, false)
        || (assertion.operator.relation == Relation::Eq && entails(assertion, denial, true))
}

pub fn check_unique_assertions<'a>(
    records: impl IntoIterator<Item = &'a Record>,
) -> Result<(), DuplicateAssertion> {
    let mut seen = BTreeMap::new();
    for record in records {
        let canonical = record.canonical_statement();
        match seen.entry(assertion_id(&canonical)) {
            Entry::Vacant(entry) => {
                entry.insert(canonical);
            }
            Entry::Occupied(entry) => {
                if entry.get() == &canonical {
                    return Err(DuplicateAssertion::Duplicate(entry.key().clone()));
                }
                return Err(DuplicateAssertion::Collision(entry.key().clone()));
            }
        }
    }
    Ok(())
}

fn overlapping_pairs<T>(
    mut left: &[T],
    mut right: &[T],
    interval: impl Fn(&T) -> &Interval,
    matches: impl Fn(&T, &T) -> bool,
) -> bool {
    while let (Some(a), Some(b)) = (left.first(), right.first()) {
        let (a_interval, b_interval) = (interval(a), interval(b));
        let left_first = if a_interval.domain != b_interval.domain {
            a_interval.domain < b_interval.domain
        } else {
            if a_interval.overlaps(b_interval) && matches(a, b) {
                return true;
            }
            compare_upper_bounds(a_interval.upper.as_ref(), b_interval.upper.as_ref()).is_le()
        };
        if left_first {
            left = &left[1..];
        } else {
            right = &right[1..];
        }
    }
    false
}

fn entails(assertion: &Meaning, denial: &Meaning, reverse: bool) -> bool {
    let (left, right) = if reverse {
        (&assertion.right, &assertion.left)
    } else {
        (&assertion.left, &assertion.right)
    };
    match &denial.alignment {
        Alignment::Collective => left == &denial.left && right == &denial.right,
        Alignment::Positional(denied) => {
            let Alignment::Positional(asserted) = &assertion.alignment else {
                return false;
            };
            if reverse {
                let asserted =
                    normalize_fragments(asserted.iter().map(Fragment::reversed).collect());
                fully_denied(&asserted, denied)
            } else {
                fully_denied(asserted, denied)
            }
        }
    }
}

fn fully_denied(asserted: &[Fragment], denied: &[Fragment]) -> bool {
    let mut candidates = asserted.iter().peekable();
    for denied in denied {
        let mut covered = &denied.origin.lower;
        loop {
            let candidate = candidates.peek().copied();
            let Some(candidate) = candidate else {
                return false;
            };
            if candidate.origin.domain != denied.origin.domain {
                if candidate.origin.domain < denied.origin.domain {
                    candidates.next();
                    continue;
                }
                return false;
            }
            if candidate
                .origin
                .upper
                .as_ref()
                .is_some_and(|upper| upper <= covered)
            {
                candidates.next();
                continue;
            }
            if &candidate.origin.lower > covered || candidate.target.domain != denied.target.domain
            {
                return false;
            }
            if candidate.slope != denied.slope || candidate.map(covered) != denied.map(covered) {
                return false;
            }
            if compare_upper_bounds(
                candidate.origin.upper.as_ref(),
                denied.origin.upper.as_ref(),
            )
            .is_ge()
            {
                break;
            }
            covered = candidate
                .origin
                .upper
                .as_ref()
                .expect("shorter interval is finite");
        }
    }
    true
}
