use std::{collections::BTreeMap, io, path::Path};

use crate::files;

#[derive(Debug, Default)]
pub struct Mappings(BTreeMap<String, Vec<String>>);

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
            let (left, right) = pair(line).map_err(|message| MappingError::Parse {
                line: index + 1,
                message,
            })?;
            mappings.insert(left, right);
            mappings.insert(right, left);
        }
        Ok(mappings)
    }

    pub fn counterparts(&self, reference: &str) -> &[String] {
        self.0.get(reference).map_or(&[], Vec::as_slice)
    }

    fn insert(&mut self, from: &str, to: &str) {
        self.0
            .entry(from.to_owned())
            .or_default()
            .push(to.to_owned());
    }
}

fn pair(line: &str) -> Result<(&str, &str), &'static str> {
    let (left, right) = line
        .split_once("<=>")
        .ok_or("expected two references joined by `<=>`")?;
    Ok((reference(left)?, reference(right)?))
}

fn reference(text: &str) -> Result<&str, &'static str> {
    let text = text.trim();
    match text.split_once("://") {
        Some((namespace, path))
            if !namespace.is_empty() && !path.is_empty() && !text.contains(char::is_whitespace) =>
        {
            Ok(text)
        }
        _ => Err("expected a reference such as `co.anilist://media/1`"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mappings_work_in_both_directions() {
        let mappings = Mappings::parse(
            "# Films\n\
             com.imdb://title/tt0851578 <=> co.anilist://media/1943 # Paprika\n\n\
             com.imdb://title/tt0851578 <=> org.themoviedb://movie/4977\n",
        )
        .unwrap();
        assert_eq!(
            mappings.counterparts("com.imdb://title/tt0851578"),
            ["co.anilist://media/1943", "org.themoviedb://movie/4977"]
        );
        assert_eq!(
            mappings.counterparts("co.anilist://media/1943"),
            ["com.imdb://title/tt0851578"]
        );
        assert!(mappings.counterparts("co.anilist://media/2").is_empty());
    }

    #[test]
    fn errors_name_the_line() {
        for text in ["", "a://b", "a://b <=> c", "a://b <=> c://d e"] {
            let result = Mappings::parse(&format!("a://1 <=> b://1\n{text}"));
            if text.is_empty() {
                assert!(result.is_ok());
            } else {
                assert!(
                    matches!(result, Err(MappingError::Parse { line: 2, .. })),
                    "{text}"
                );
            }
        }
    }
}
