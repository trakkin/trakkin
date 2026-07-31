mod ast;
mod parse;

use std::{collections::BTreeMap, io, path::Path};

pub use ast::Selection;

use crate::files;
use ast::{Operator, Selector, Value};

#[derive(Debug, Default)]
pub struct Mappings(BTreeMap<String, Vec<(Selection, Selection)>>);

#[derive(Debug, thiserror::Error)]
pub enum MappingError {
    #[error("mappings.trk could not be read: {0}")]
    Read(#[from] io::Error),
    #[error("mappings.trk is invalid on line {line}: {message}")]
    Parse { line: usize, message: &'static str },
}

impl Mappings {
    pub fn load(data_directory: &Path) -> Result<Self, MappingError> {
        Self::parse(&files::read_or_empty(&data_directory.join("mappings.trk"))?)
    }

    pub fn parse(text: &str) -> Result<Self, MappingError> {
        let mut mappings = Self::default();
        for (index, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let statement = parse::statement(line).map_err(|message| MappingError::Parse {
                line: index + 1,
                message,
            })?;
            if statement.operator == Operator::Equals {
                mappings.insert(statement.right.clone(), statement.left.clone());
            }
            mappings.insert(statement.left, statement.right);
        }
        Ok(mappings)
    }

    pub fn counterparts(&self, address: &Selection) -> impl Iterator<Item = Selection> {
        self.0
            .get(&address.reference)
            .into_iter()
            .flatten()
            .filter_map(|(from, to)| translate(address, from, to))
    }

    fn insert(&mut self, from: Selection, to: Selection) {
        self.0
            .entry(from.reference.clone())
            .or_default()
            .push((from, to));
    }
}

fn translate(address: &Selection, from: &Selection, to: &Selection) -> Option<Selection> {
    let offset = match (&address.selector, &from.selector) {
        (None, None) => 0,
        (Some(address), Some(from)) => offset(address, from)?,
        _ => return None,
    };
    let mut target = to.clone();
    for value in target
        .selector
        .iter_mut()
        .flat_map(|selector| selector.predicates.values_mut())
    {
        if let Value::Range { lower, .. } = *value {
            *value = Value::Scalar(lower.checked_add(offset)?);
        }
    }
    Some(target)
}

fn offset(address: &Selector, from: &Selector) -> Option<u32> {
    if address.target != from.target || !address.predicates.keys().eq(from.predicates.keys()) {
        return None;
    }
    let mut offset = 0;
    for (value, from) in address.predicates.values().zip(from.predicates.values()) {
        let Value::Scalar(value) = *value else {
            return None;
        };
        match *from {
            Value::Scalar(expected) if value == expected => {}
            Value::Range { lower, upper }
                if value >= lower && upper.is_none_or(|upper| value <= upper) =>
            {
                offset = value - lower;
            }
            _ => return None,
        }
    }
    Some(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counterparts(mappings: &str, address: &str) -> Vec<String> {
        Mappings::parse(mappings)
            .unwrap()
            .counterparts(&address.parse().unwrap())
            .map(|address| address.to_string())
            .collect()
    }

    #[test]
    fn films_work_in_both_directions() {
        let mappings = "# Films\n\
             com.imdb://title/tt0851578 <=> co.anilist://media/1943 # Paprika\n\n\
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
            assert_eq!(counterparts(mappings, address), expected, "{address}");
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
                vec!["a://1 :: episode(episode=7, season=1)"],
            ),
            ("b://3", vec!["a://1 :: episode(episode=3, season=0)"]),
            ("a://1", vec![]),
            ("a://1 :: episode(episode=3)", vec![]),
        ] {
            assert_eq!(counterparts(mappings, address), expected, "{address}");
        }
    }

    #[test]
    fn errors_name_the_line() {
        for text in [
            "a://b",
            "a://b <=> c",
            "a://b <=> c://d e",
            "a://b :: episode <=> c://d",
            "a://b :: episode(episode=x) <=> c://d",
            "a://b :: episode(episode=1, episode=2) <=> c://d",
            "a://b :: episode(season=1..2, episode=1..2) <=> c://d :: episode(episode=1..2)",
            "a://b :: episode(episode=2..1) <=> c://d :: episode(episode=2..1)",
            "a://b :: episode(episode=1..12) <=> c://d",
            "a://b :: episode(episode=1..12) <=> c://d :: episode(episode=1..13)",
            "a://b :: episode(episode=1..12) <=> c://d :: episode(episode=1..)",
        ] {
            let result = Mappings::parse(&format!("a://1 <=> b://1\n{text}"));
            assert!(
                matches!(result, Err(MappingError::Parse { line: 2, .. })),
                "{text}"
            );
        }
    }
}
