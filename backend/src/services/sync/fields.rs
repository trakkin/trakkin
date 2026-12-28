use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{
    Contributor, Resolver, Selection,
    coverage::{Graph, UnitKey, item_units, source_units},
};
use crate::models::catalog::{Field, FieldValue, Item, ItemValue};

#[derive(Default)]
pub(super) struct Observations<'a>(BTreeMap<UnitKey, Vec<(Uuid, &'a Item)>>);

pub(super) struct Decision {
    pub value: FieldValue,
    pub contributors: BTreeSet<Contributor>,
    pub fallback: bool,
}

pub(super) enum Resolution {
    Missing,
    Conflict,
    Invalid,
    Known(Decision),
}

impl<'a> Observations<'a> {
    pub fn insert(&mut self, graph: &Graph, item: &'a Item, source: Uuid, destination: Uuid) {
        if item.state.as_ref().is_some_and(|state| state.tracked) {
            for reference in graph.equivalent_units(source_units(item, destination)) {
                self.0.entry(reference).or_default().push((source, item));
            }
        }
    }

    pub fn missing<'b>(&'b self, tracked: &'b BTreeSet<UnitKey>) -> impl Iterator<Item = &'b str> {
        self.0
            .keys()
            .filter(|key| !tracked.contains(*key))
            .map(|(domain, _)| domain.root().as_str())
    }

    pub fn matched(&self, item: &Item) -> Vec<(Uuid, &'a Item)> {
        let mut seen = BTreeSet::new();
        item_units(item)
            .into_iter()
            .flat_map(|interval| {
                self.0
                    .get(&(interval.domain, interval.lower))
                    .into_iter()
                    .flatten()
                    .copied()
            })
            .filter(|(source, item)| seen.insert((*source, item.key.as_str())))
            .collect()
    }
}

pub(super) fn scalar_fields(selection: Selection) -> &'static [Field] {
    match selection {
        Selection::Progress | Selection::History | Selection::Membership => &[],
        Selection::Notes => &[Field::Note],
        Selection::Rating => &[Field::Rating],
        Selection::Status => &[Field::Status],
        Selection::Dates => &[Field::Started, Field::Finished],
        Selection::Completions => &[Field::Completions],
    }
}

pub(super) fn membership(
    target: &Item,
    matches: &[(Uuid, &Item)],
    route: &super::MembershipRoute,
) -> Resolution {
    let input = route.input();
    let output = route.output();
    let mut candidates = matches.iter().filter(|(id, _)| *id == route.source);
    let Some((_, item)) = candidates.next() else {
        return Resolution::Missing;
    };
    if candidates.next().is_some() {
        return Resolution::Conflict;
    }
    let Some(observation) = item
        .state
        .as_ref()
        .and_then(|state| state.observation(&input))
    else {
        return Resolution::Missing;
    };
    let Some(ItemValue::Flag(member)) = observation.value else {
        return Resolution::Invalid;
    };
    if !member
        && (!route.mirror
            || target.state.as_ref().and_then(|s| s.value(&output))
                != Some(&Some(ItemValue::Flag(true))))
    {
        return Resolution::Missing;
    }
    Resolution::Known(Decision {
        value: FieldValue {
            field: output,
            value: Some(ItemValue::Flag(member)),
            changed_at: None,
        },
        contributors: BTreeSet::from([Contributor::observed(route.source, item, observation)]),
        fallback: false,
    })
}

pub(super) fn resolve(
    target: &Item,
    matches: &[(Uuid, &Item)],
    sources: &[Uuid],
    field: &Field,
    resolver: Resolver,
) -> Resolution {
    let mut options = Vec::new();
    for &source in sources {
        let mut candidate: Option<Decision> = None;
        for (_, item) in matches.iter().filter(|(id, _)| *id == source) {
            let Some(observed) = item
                .state
                .as_ref()
                .and_then(|state| state.observation(field))
            else {
                continue;
            };
            let mut contributor = item
                .upstream
                .get(field)
                .cloned()
                .unwrap_or_else(|| Contributor::observed(source, item, observed));
            let mut value = contributor
                .observation
                .clone()
                .unwrap_or_else(|| observed.clone());
            if let Some(ItemValue::Rating(rating)) = &mut value.value {
                let Some((from, to)) = contributor.scale.as_ref().zip(target.rating_scale.as_ref())
                else {
                    return Resolution::Invalid;
                };
                let Some(converted) = from.convert(rating, to) else {
                    return Resolution::Invalid;
                };
                contributor.rounded = to.convert(&converted, from) != from.convert(rating, from);
                *rating = converted;
            }
            match &mut candidate {
                None => {
                    candidate = Some(Decision {
                        value,
                        contributors: BTreeSet::from([contributor]),
                        fallback: false,
                    })
                }
                Some(prior) if prior.value.value == value.value => {
                    prior.value.changed_at = prior
                        .value
                        .changed_at
                        .zip(value.changed_at)
                        .map(|(a, b)| a.max(b));
                    prior.contributors.insert(contributor);
                }
                _ => return Resolution::Conflict,
            }
        }
        options.extend(candidate);
    }
    if options.is_empty() {
        return Resolution::Missing;
    }
    let comparable = options.iter().all(|d| d.value.changed_at.is_some());
    let mut options = options.into_iter();
    let Some(mut chosen) = options.next() else {
        return Resolution::Missing;
    };
    for other in options {
        match resolver {
            Resolver::Unanimous if chosen.value.value != other.value.value => {
                return Resolution::Conflict;
            }
            Resolver::Unanimous => chosen.contributors.extend(other.contributors),
            Resolver::Latest
                if !comparable || other.value.changed_at == chosen.value.changed_at =>
            {
                chosen.fallback = true
            }
            Resolver::Latest if other.value.changed_at > chosen.value.changed_at => chosen = other,
            Resolver::Maximum
                if score(other.value.value.as_ref()) > score(chosen.value.value.as_ref()) =>
            {
                chosen = other
            }
            _ => {}
        }
    }
    if resolver == Resolver::Maximum && score(chosen.value.value.as_ref()).is_none() {
        return Resolution::Invalid;
    }
    chosen.value.changed_at = None;
    Resolution::Known(chosen)
}

fn score(value: Option<&ItemValue>) -> Option<Decimal> {
    match value? {
        ItemValue::Count(value) => Some(Decimal::from(*value)),
        ItemValue::Rating(value) => value.parse().ok(),
        _ => None,
    }
}
