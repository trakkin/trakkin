use std::{cmp::Ordering, collections::BTreeMap};

use num_bigint::BigInt;
use num_rational::BigRational;
use serde_json::{Value as Json, json};

use crate::{
    Digest, Identifier, NativeRef, Operator, Polarity, Record, Relation, canonical::fraction,
    domain_digest,
};

pub type Coordinates = BTreeMap<Identifier, String>;

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum Domain {
    Id(NativeRef),
    Axis {
        root: NativeRef,
        target: Identifier,
        axis: Identifier,
        at: Coordinates,
    },
    Point {
        root: NativeRef,
        target: Identifier,
        at: Coordinates,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Interval {
    pub domain: Domain,
    pub lower: BigRational,
    pub upper: Option<BigRational>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fragment {
    pub origin: Interval,
    pub target: Interval,
    pub slope: BigRational,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Alignment {
    Collective,
    Positional(Vec<Fragment>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Meaning {
    pub operator: Operator,
    pub left: Vec<Interval>,
    pub right: Vec<Interval>,
    pub alignment: Alignment,
}

impl Domain {
    pub fn json(&self) -> Json {
        match self {
            Self::Id(reference) => json!(["id", reference]),
            Self::Axis {
                root,
                target,
                axis,
                at,
            } => json!(["axis", root, target, axis, at]),
            Self::Point { root, target, at } => json!(["point", root, target, at]),
        }
    }

    pub fn root(&self) -> &NativeRef {
        match self {
            Self::Id(root) | Self::Axis { root, .. } | Self::Point { root, .. } => root,
        }
    }
}

impl Interval {
    pub fn native(reference: NativeRef) -> Self {
        Self {
            domain: Domain::Id(reference),
            lower: integer(0),
            upper: Some(integer(1)),
        }
    }

    pub fn overlaps(&self, other: &Self) -> bool {
        self.domain == other.domain
            && self.upper.as_ref().is_none_or(|upper| &other.lower < upper)
            && other.upper.as_ref().is_none_or(|upper| &self.lower < upper)
    }

    pub fn width(&self) -> Option<BigRational> {
        self.upper.as_ref().map(|upper| upper - &self.lower)
    }

    pub fn is_whole_position(&self) -> bool {
        self.lower.is_integer() && self.width().is_some_and(|width| width == integer(1))
    }

    pub fn contains(&self, other: &Self) -> bool {
        self.domain == other.domain
            && self.lower <= other.lower
            && compare_upper_bounds(self.upper.as_ref(), other.upper.as_ref()).is_ge()
    }

    fn json(&self) -> Json {
        json!([
            self.domain.json(),
            fraction(&self.lower),
            self.upper.as_ref().map(fraction)
        ])
    }
}

pub fn compare_upper_bounds(a: Option<&BigRational>, b: Option<&BigRational>) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => a.cmp(b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

impl Fragment {
    pub fn reversed(&self) -> Self {
        Self {
            origin: self.target.clone(),
            target: self.origin.clone(),
            slope: self.slope.recip(),
        }
    }

    pub fn map(&self, point: &BigRational) -> BigRational {
        &self.target.lower + (point - &self.origin.lower) * &self.slope
    }

    fn json(&self) -> Json {
        if self.origin.upper.is_none() {
            json!([
                self.origin.json(),
                self.target.json(),
                fraction(&self.slope)
            ])
        } else {
            json!([self.origin.json(), self.target.json()])
        }
    }
}

impl Meaning {
    pub fn fingerprint(&self) -> Digest {
        domain_digest("trakkin:meaning:v1", self.canonical_json().as_bytes())
    }

    pub fn canonical_json(&self) -> String {
        let authored = self.encode(false);
        if self.operator.relation == Relation::Eq {
            authored.min(self.encode(true))
        } else {
            authored
        }
    }

    fn encode(&self, reverse: bool) -> String {
        let polarity = match self.operator.polarity {
            Polarity::Assert => "assert",
            Polarity::Reject => "reject",
        };
        let (left, right) = if reverse {
            (&self.right, &self.left)
        } else {
            (&self.left, &self.right)
        };
        let coverage =
            |intervals: &[Interval]| intervals.iter().map(Interval::json).collect::<Vec<_>>();
        let relation = self.operator.relation.as_str();
        match &self.alignment {
            Alignment::Collective => json!([
                polarity,
                relation,
                "collective",
                coverage(left),
                coverage(right)
            ]),
            Alignment::Positional(fragments) => {
                let reversed;
                let fragments = if reverse {
                    reversed =
                        normalize_fragments(fragments.iter().map(Fragment::reversed).collect());
                    &reversed
                } else {
                    fragments
                };
                json!([
                    polarity,
                    relation,
                    "positional",
                    coverage(left),
                    coverage(right),
                    fragments.iter().map(Fragment::json).collect::<Vec<_>>()
                ])
            }
        }
        .to_string()
    }

    pub fn from_canonical_json(input: &str) -> Option<Self> {
        fn interval(value: &Json) -> Option<Interval> {
            let [domain, lower, upper] = value.as_array()?.as_slice() else {
                return None;
            };
            let domain = match domain.as_array()?.as_slice() {
                [tag, reference] if tag == "id" => Domain::Id(reference.as_str()?.parse().ok()?),
                [tag, root, target, at] if tag == "point" => Domain::Point {
                    root: root.as_str()?.parse().ok()?,
                    target: target.as_str()?.parse().ok()?,
                    at: serde_json::from_value(at.clone()).ok()?,
                },
                [tag, root, target, axis, at] if tag == "axis" => Domain::Axis {
                    root: root.as_str()?.parse().ok()?,
                    target: target.as_str()?.parse().ok()?,
                    axis: axis.as_str()?.parse().ok()?,
                    at: serde_json::from_value(at.clone()).ok()?,
                },
                _ => return None,
            };
            let lower = lower.as_str()?.parse::<BigRational>().ok()?;
            let upper = if upper.is_null() {
                None
            } else {
                Some(upper.as_str()?.parse::<BigRational>().ok()?)
            };
            match &domain {
                Domain::Axis { axis, at, .. } if at.contains_key(axis) => return None,
                Domain::Id(_) | Domain::Point { .. } if upper.is_none() => return None,
                _ => (),
            }
            upper
                .as_ref()
                .is_none_or(|upper| &lower < upper)
                .then_some(Interval {
                    domain,
                    lower,
                    upper,
                })
        }
        fn fragment(value: &Json) -> Option<Fragment> {
            let [origin, target, tail @ ..] = value.as_array()?.as_slice() else {
                return None;
            };
            let (origin, target) = (interval(origin)?, interval(target)?);
            let slope = match (&origin.upper, &target.upper, tail) {
                (Some(a), Some(b), []) => (b - &target.lower) / (a - &origin.lower),
                (None, None, [slope]) => slope.as_str()?.parse::<BigRational>().ok()?,
                _ => return None,
            };
            (slope > integer(0)).then_some(Fragment {
                origin,
                target,
                slope,
            })
        }
        let document: Json = serde_json::from_str(input).ok()?;
        let [polarity, relation, mode, left, right, tail @ ..] = document.as_array()?.as_slice()
        else {
            return None;
        };
        let meaning = Self {
            operator: Operator {
                polarity: match polarity.as_str()? {
                    "assert" => Polarity::Assert,
                    "reject" => Polarity::Reject,
                    _ => return None,
                },
                relation: match relation.as_str()? {
                    "eq" => Relation::Eq,
                    "implies" => Relation::Implies,
                    _ => return None,
                },
            },
            left: left
                .as_array()?
                .iter()
                .map(interval)
                .collect::<Option<_>>()?,
            right: right
                .as_array()?
                .iter()
                .map(interval)
                .collect::<Option<_>>()?,
            alignment: match (mode.as_str()?, tail) {
                ("collective", []) => Alignment::Collective,
                ("positional", [fragments]) => Alignment::Positional(
                    fragments
                        .as_array()?
                        .iter()
                        .map(fragment)
                        .collect::<Option<_>>()?,
                ),
                _ => return None,
            },
        };
        (meaning.canonical_json() == input).then_some(meaning)
    }
}

pub(crate) fn normalize_fragments(mut fragments: Vec<Fragment>) -> Vec<Fragment> {
    fragments.sort_unstable_by(|a, b| {
        interval_order(&a.origin, &b.origin).then_with(|| interval_order(&a.target, &b.target))
    });
    let mut normalized: Vec<Fragment> = Vec::new();
    for fragment in fragments {
        if let Some(previous) = normalized.last_mut()
            && previous.origin.domain == fragment.origin.domain
            && previous.target.domain == fragment.target.domain
            && previous.origin.upper.as_ref() == Some(&fragment.origin.lower)
            && previous.target.upper.as_ref() == Some(&fragment.target.lower)
            && previous.slope == fragment.slope
        {
            previous.origin.upper = fragment.origin.upper;
            previous.target.upper = fragment.target.upper;
        } else {
            normalized.push(fragment);
        }
    }
    normalized
}

pub(crate) fn integer(value: impl Into<BigInt>) -> BigRational {
    BigRational::from_integer(value.into())
}

pub(crate) fn interval_order(left: &Interval, right: &Interval) -> Ordering {
    left.domain
        .cmp(&right.domain)
        .then_with(|| left.lower.cmp(&right.lower))
        .then_with(|| compare_upper_bounds(left.upper.as_ref(), right.upper.as_ref()))
}

pub fn evaluation_json(record: &Record, meaning: &Meaning) -> serde_json::Result<Json> {
    Ok(json!({
        "id": record.assertion_id(),
        "record_token": record.revision(),
        "fingerprint": meaning.fingerprint(),
        "statement": record.canonical_statement(),
        "meaning": serde_json::from_str::<Json>(&meaning.canonical_json())?,
    }))
}
