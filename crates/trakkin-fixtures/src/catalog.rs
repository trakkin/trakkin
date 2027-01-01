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
