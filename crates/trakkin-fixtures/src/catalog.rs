use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::{
    Scenario,
    Service::{self, AnimeTracker, BookTracker, GameTracker, MediaServer, TvTracker},
    Universe,
};

// IDs are positions in the snapshot. Keep the scenario titles at the front when refreshing it.
static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
    serde_json::from_str(include_str!("catalog.json")).expect("valid demo catalog")
});

#[derive(Deserialize)]
struct Catalog {
    anime: Vec<Work>,
    parts: [Work; 2],
    remake: Work,
    manga: Vec<Work>,
    episodes: Vec<Work>,
    video: Vec<Work>,
}

#[derive(Deserialize)]
pub(crate) struct Work {
    pub title: String,
    pub year: u32,
    pub units: u32,
    image: String,
    pub anilist: Option<u32>,
    myanimelist: Option<u32>,
    tmdb: Option<u32>,
    #[cfg(feature = "corpus")]
    tvdb: Option<u32>,
    #[serde(flatten)]
    pub details: Details,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Details {
    pub kind: String,
    pub native: Option<String>,
    pub volumes: Option<u32>,
    pub minutes: Option<u32>,
}

impl Service {
    pub fn namespaces(self) -> &'static [&'static str] {
        match self {
            TvTracker => &["org.themoviedb", "net.myanimelist"],
            AnimeTracker => &["co.anilist"],
            MediaServer => &["org.themoviedb"],
            BookTracker => &["net.myanimelist"],
            GameTracker => &["example.game-tracker"],
        }
    }

    pub fn native_reference(self, id: u32) -> String {
        let index = id.saturating_sub(1) as usize;
        let anime = CATALOG.anime.get(index);
        // Load scenarios outgrow the snapshot. Keep their IDs outside the catalog range.
        let generated = 100_000_000_u32.saturating_add(id);
        match self {
            TvTracker | MediaServer if id == 1 => {
                format!("org.themoviedb://tv/{}", CATALOG.anime[0].tmdb.unwrap())
            }
            TvTracker => format!(
                "net.myanimelist://anime/{}",
                anime.and_then(|w| w.myanimelist).unwrap_or(generated)
            ),
            AnimeTracker if id == crate::SECOND_PART => {
                format!("co.anilist://media/{}", CATALOG.parts[1].anilist.unwrap())
            }
            AnimeTracker => format!(
                "co.anilist://media/{}",
                anime.and_then(|w| w.anilist).unwrap_or(generated)
            ),
            BookTracker => format!(
                "net.myanimelist://manga/{}",
                CATALOG
                    .manga
                    .get(index)
                    .and_then(|w| w.myanimelist)
                    .unwrap_or(generated)
            ),
            MediaServer if (2..=series_end()).contains(&id) => {
                format!(
                    "org.themoviedb://episode/{}",
                    CATALOG.episodes[index - 1].tmdb.unwrap()
                )
            }
            MediaServer => {
                let kind = if movie(id) { "movie" } else { "tv" };
                let key = video(id).and_then(|work| work.tmdb).unwrap_or(generated);
                format!("org.themoviedb://{kind}/{key}")
            }
            GameTracker => self.reference(id),
        }
    }

    pub fn native_id(self, reference: &str) -> Option<u32> {
        // The conflicts scenario swaps the production in the fifth slot.
        if self == AnimeTracker && reference == "co.anilist://media/5114" {
            return Some(5);
        }
        static KEYS: LazyLock<std::collections::BTreeMap<String, u32>> = LazyLock::new(|| {
            let mut keys = std::collections::BTreeMap::new();
            for (service, count) in [
                (TvTracker, CATALOG.anime.len()),
                (AnimeTracker, CATALOG.anime.len()),
                (BookTracker, CATALOG.manga.len()),
                (MediaServer, series_end() as usize + CATALOG.video.len()),
            ] {
                for id in 1..=count as u32 {
                    keys.insert(service.native_reference(id), id);
                }
            }
            keys.insert(
                AnimeTracker.native_reference(crate::SECOND_PART),
                crate::SECOND_PART,
            );
            keys
        });
        let id = if let Some(id) = KEYS.get(reference) {
            *id
        } else {
            let key: u32 = reference.rsplit_once('/')?.1.parse().ok()?;
            if self == GameTracker {
                key
            } else {
                key.checked_sub(100_000_000)?
            }
        };
        (id != 0 && self.native_reference(id) == reference).then_some(id)
    }
}

#[cfg(feature = "corpus")]
pub(crate) fn print_pairs() -> impl Iterator<Item = (u32, u32)> {
    CATALOG
        .manga
        .iter()
        .filter_map(|work| Some((work.anilist?, work.myanimelist?)))
}

#[cfg(feature = "corpus")]
pub(crate) fn video_pairs() -> impl Iterator<Item = (bool, u32, u32)> {
    CATALOG
        .video
        .iter()
        .filter_map(|work| Some((work.details.kind == "movie", work.tmdb?, work.tvdb?)))
}

impl Universe {
    pub fn artwork(&self, service: Service, id: u32) -> Option<&'static str> {
        self.work(service, id).map(|work| work.image.as_str())
    }

    pub(crate) fn work(&self, service: Service, id: u32) -> Option<&'static Work> {
        let index = id.checked_sub(1)? as usize;
        match service {
            AnimeTracker if id == 1 && self.split() => Some(&CATALOG.parts[0]),
            AnimeTracker if self.is_split_part(service, id) => Some(&CATALOG.parts[1]),
            AnimeTracker if id == 5 && self.includes(Scenario::Conflicts) => Some(&CATALOG.remake),
            TvTracker | AnimeTracker => CATALOG.anime.get(index),
            BookTracker => CATALOG.manga.get(index),
            MediaServer if id == 1 => CATALOG.anime.first(),
            MediaServer if id <= series_end() => CATALOG.episodes.get(index - 1),
            MediaServer => video(id),
            GameTracker => None,
        }
    }

    pub(crate) fn server_length(&self) -> u32 {
        series_end() + self.tracked().min(CATALOG.video.len() as u32)
    }
}

// The first series exposes individual episodes for the sync demo.
fn series_end() -> u32 {
    1 + CATALOG.episodes.len() as u32
}

fn video(id: u32) -> Option<&'static Work> {
    CATALOG
        .video
        .get(id.checked_sub(series_end() + 1)? as usize)
}

pub(crate) fn movie(id: u32) -> bool {
    video(id).is_some_and(|work| work.details.kind == "movie")
}

#[cfg(feature = "corpus")]
pub(crate) fn episodes(id: u32) -> u32 {
    CATALOG
        .anime
        .get((id - 1) as usize)
        .map_or(24, |work| work.units)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, SECOND_PART};

    #[test]
    fn the_default_libraries_have_artwork_and_valid_progress() {
        let world = Options::default().universe(None).unwrap();
        for service in [TvTracker, AnimeTracker, BookTracker, MediaServer] {
            for offset in 0..world.length(service) {
                let id = world.item_id(service, offset);
                let entry = world.entry(service, id).unwrap();
                let reference = entry.reference.clone();
                assert_eq!(service.native_id(&reference), Some(id));
                assert!(
                    service
                        .namespaces()
                        .contains(&reference.split_once("://").unwrap().0)
                );
                assert!(entry.progress <= entry.total && entry.total > 0);
                assert!(world.artwork(service, id).unwrap().starts_with("https://"));
            }
        }
        let entire = world.entry(TvTracker, 1).unwrap();
        let first = world.entry(AnimeTracker, 1).unwrap();
        let second = world.entry(AnimeTracker, SECOND_PART).unwrap();
        assert_eq!(entire.total, first.total + second.total);
        assert_eq!(entire.total + 1, series_end());
    }
}
