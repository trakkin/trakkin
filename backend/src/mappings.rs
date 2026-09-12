use std::{collections::BTreeMap, io, sync::Arc};

use num_rational::BigRational;
use trakkin_mappings_corpus::{Error as CorpusError, Snapshot};
use trakkin_mappings_language::{
    Alignment, Diagnostic, Domain, EvaluationBudget, Fragment, Interval, Polarity, Relation,
    ResolutionLimit, evaluate, exact_coordinate, parse, parse_selection, resolve,
};

use crate::error::{ApplicationError, ApplicationErrorCode};

const RESOLUTION_WORK: usize = 1_000_000;

#[derive(Debug, Default)]
pub struct Mappings(BTreeMap<Domain, Vec<Fragment>>);

// One film, or one episode of a show.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Position {
    pub domain: Domain,
    pub start: BigRational,
}

#[derive(Debug, thiserror::Error)]
pub enum MappingError {
    #[error("mappings.trk could not be read: {0}")]
    Read(#[from] io::Error),
    #[error("mappings.trk is invalid on line {line}: {message}")]
    Invalid { line: usize, message: String },
    #[error("the mapping source could not be read: {0}")]
    Corpus(#[from] CorpusError),
    #[error("the mappings are too complex: {0}")]
    Limit(#[from] ResolutionLimit),
}

impl From<MappingError> for ApplicationError {
    fn from(error: MappingError) -> Self {
        Self::new(ApplicationErrorCode::InvalidMappings, error.to_string())
    }
}

impl Mappings {
    pub fn resolve(text: &str, sources: &[Arc<Snapshot>]) -> Result<Self, MappingError> {
        let invalid = |error: Diagnostic| MappingError::Invalid {
            line: text[..error.span.start].matches('\n').count() + 1,
            message: error.message,
        };
        let mut budget = EvaluationBudget::default();
        let mut claims = Vec::new();
        for record in parse(text).map_err(invalid)?.records() {
            claims.push((0, evaluate(record, &mut budget).map_err(invalid)?));
        }
        for (snapshot, priority) in sources.iter().zip(1..) {
            for (_, assertion) in snapshot.assertions(None, snapshot.len()) {
                claims.push((priority, assertion.evaluated()));
            }
        }
        let mut mappings = Self::default();
        for meaning in resolve(claims, RESOLUTION_WORK)?.effective {
            let Some(meaning) = meaning else { continue };
            let Alignment::Positional(fragments) = meaning.alignment else {
                continue;
            };
            if meaning.operator.polarity == Polarity::Reject {
                continue;
            }
            for fragment in fragments {
                if meaning.operator.relation == Relation::Eq {
                    mappings.insert(fragment.reversed());
                }
                mappings.insert(fragment);
            }
        }
        Ok(mappings)
    }

    pub fn counterparts(&self, position: &Position) -> impl Iterator<Item = Position> {
        let interval = position.interval();
        self.0
            .get(&position.domain)
            .into_iter()
            .flatten()
            .filter(move |fragment| fragment.origin.contains(&interval))
            .filter_map(|fragment| {
                let end = &position.start + BigRational::from_integer(1.into());
                Position::from_interval(&Interval {
                    domain: fragment.target.domain.clone(),
                    lower: fragment.map(&position.start),
                    upper: Some(fragment.map(&end)),
                })
            })
    }

    fn insert(&mut self, fragment: Fragment) {
        self.0
            .entry(fragment.origin.domain.clone())
            .or_default()
            .push(fragment);
    }
}

impl Position {
    pub fn reference(reference: &str) -> Option<Self> {
        Self::from_interval(&Interval::native(reference.parse().ok()?))
    }

    pub fn selection(selection: &str) -> Option<Self> {
        let selection = parse_selection(selection).ok()?;
        if selection.selector.is_none() {
            return Self::from_interval(&Interval::native(selection.root));
        }
        Self::from_interval(&exact_coordinate(&selection).ok()?)
    }

    pub fn count(reference: &str, axis: &str, count: u32) -> Option<Self> {
        Some(Self {
            domain: Domain::Axis {
                root: reference.parse().ok()?,
                target: axis.parse().ok()?,
                axis: axis.parse().ok()?,
                at: BTreeMap::new(),
            },
            start: BigRational::from_integer(count.into()),
        })
    }

    fn from_interval(interval: &Interval) -> Option<Self> {
        interval.is_whole_position().then(|| Self {
            domain: interval.domain.clone(),
            start: interval.lower.clone(),
        })
    }

    fn interval(&self) -> Interval {
        Interval {
            domain: self.domain.clone(),
            lower: self.start.clone(),
            upper: Some(&self.start + BigRational::from_integer(1.into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counterparts(mappings: &str, address: &str) -> Vec<Position> {
        Mappings::resolve(mappings, &[])
            .unwrap()
            .counterparts(&Position::selection(address).unwrap())
            .collect()
    }

    fn positions(addresses: &[&str]) -> Vec<Position> {
        let positions = addresses.iter().map(|address| Position::selection(address));
        positions.map(Option::unwrap).collect()
    }

    #[test]
    fn films_work_in_both_directions() {
        let mappings = "# Paprika\n\
             com.imdb://title/tt0851578 <=> co.anilist://media/1943\n\n\
             com.imdb://title/tt0851578 => org.themoviedb://movie/4977\n";
        for (address, expected) in [
            (
                "com.imdb://title/tt0851578",
                vec!["co.anilist://media/1943", "org.themoviedb://movie/4977"],
            ),
            (
                "co.anilist://media/1943",
                vec!["com.imdb://title/tt0851578"],
            ),
            ("org.themoviedb://movie/4977", vec![]),
            ("co.anilist://media/2", vec![]),
        ] {
            assert_eq!(
                counterparts(mappings, address),
                positions(&expected),
                "{address}"
            );
        }
    }

    #[test]
    fn ranges_keep_the_distance_from_their_start() {
        let mappings = "\
            a://1 :: episode(season=1, episode=1..12) <=> b://1 :: episode(episode=1..12)\n\
            a://1 :: episode(season=2, episode=1..) <=> b://2 :: episode(episode=1..)\n\
            a://1 :: episode(season=0, episode=3) <=> b://3\n";
        for (address, expected) in [
            (
                "a://1 :: episode(season=1, episode=12)",
                vec!["b://1 :: episode(episode=12)"],
            ),
            ("a://1 :: episode(season=1, episode=13)", vec![]),
            (
                "a://1 :: episode(season=2, episode=40)",
                vec!["b://2 :: episode(episode=40)"],
            ),
            ("a://1 :: episode(season=0, episode=3)", vec!["b://3"]),
            (
                "b://1 :: episode(episode=7)",
                vec!["a://1 :: episode(season=1, episode=7)"],
            ),
            ("a://1", vec![]),
        ] {
            assert_eq!(
                counterparts(mappings, address),
                positions(&expected),
                "{address}"
            );
        }
    }

    #[test]
    fn denials_and_collections_have_no_counterpart() {
        let mappings = "\
            a://1 :: episode(episode=1..12) <=> b://1 :: episode(episode=1..12)\n\
            # A recap\n\
            a://1 :: episode(episode=6) !<=> b://1 :: episode(episode=6)\n\
            a://2 :: episode(episode=1) <=> {c://1, c://2}\n";
        for (address, expected) in [
            (
                "a://1 :: episode(episode=5)",
                vec!["b://1 :: episode(episode=5)"],
            ),
            ("a://1 :: episode(episode=6)", vec![]),
            ("a://2 :: episode(episode=1)", vec![]),
        ] {
            assert_eq!(
                counterparts(mappings, address),
                positions(&expected),
                "{address}"
            );
        }
    }

    #[test]
    fn errors_name_the_line() {
        for text in [
            "a://b",
            "a://b <=> c",
            "a://b :: episode(episode=2..1) <=> c://d",
        ] {
            let result = Mappings::resolve(&format!("a://1 <=> b://1\n{text}"), &[]);
            assert!(
                matches!(result, Err(MappingError::Invalid { line: 2, .. })),
                "{text}"
            );
        }
    }
}
