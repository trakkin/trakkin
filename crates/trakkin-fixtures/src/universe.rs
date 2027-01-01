use serde::{Deserialize, Serialize};

use crate::{
    Details, SECOND_PART, Scenario,
    Service::{self, AnimeTracker, BookTracker, GameTracker, MediaServer, TvTracker},
    Universe,
};

const ADJECTIVES: &[&str] = &[
    "Hidden",
    "Shattered",
    "Golden",
    "Azure",
    "Vanishing",
    "Paper",
    "Forgotten",
    "Glass",
    "Silent",
    "Silver",
    "Endless",
    "Midnight",
];
const NOUNS: &[&str] = &[
    "Orchard",
    "Islands",
    "Observatory",
    "Harbor",
    "Calendar",
    "Machine",
    "Archive",
    "Atlas",
    "City",
    "Rain",
    "Lighthouse",
    "Journey",
];

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Entry {
    pub id: u32,
    pub reference: String,
    pub title: String,
    pub year: u32,
    pub details: Option<Details>,
    pub color: u32,
    pub scale: u32,
    pub total: u32,
    pub tracked: bool,
    pub progress: u32,
    pub status: String,
    pub passes: u32,
    pub rating: Option<u32>,
    pub listed: bool,
    pub note: String,
    pub revision: u64,
}

#[derive(Deserialize, Serialize)]
pub struct Page {
    pub entries: Vec<Entry>,
    pub next: Option<u32>,
}

#[derive(Clone, Copy, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    #[default]
    Update,
    Create,
    Remove,
}

#[derive(Default, Deserialize, Serialize)]
pub struct Change {
    pub id: u32,
    pub expected: u64,
    pub kind: ChangeKind,
    pub progress: Option<u32>,
    pub status: Option<String>,
    pub passes: Option<u32>,
    pub rating: Option<u32>,
    pub clear_rating: bool,
    pub listed: Option<bool>,
    pub note: Option<String>,
}

impl Universe {
    pub fn title(&self, id: u32) -> String {
        match id {
            1 => "The Last Meridian".into(),
            2 => "Signal at Dawn".into(),
            3 => "Small Hours".into(),
            4 => "Borrowed Skies".into(),
            5 => "North of Winter".into(),
            6 => "The Second Ocean".into(),
            7 => "Lost in Transit".into(),
            8 => "Lantern Festival".into(),
            _ => {
                let n = self.random(id);
                format!(
                    "{} {} \u{b7} {id}",
                    ADJECTIVES[n as usize % ADJECTIVES.len()],
                    NOUNS[(n >> 16) as usize % NOUNS.len()]
                )
            }
        }
    }

    pub fn year(&self, id: u32) -> u32 {
        1980 + (self.random(id) % 45) as u32
    }

    pub fn color(&self, id: u32) -> u32 {
        self.random(id) as u32
    }

    pub fn split(&self) -> bool {
        self.includes(Scenario::Partial)
    }

    pub fn length(&self, service: Service) -> u32 {
        if self.tracked() == 0 {
            return 0;
        }
        match service {
            MediaServer => self.server_length(),
            AnimeTracker => self.tracked() + u32::from(self.split()),
            _ => self.tracked(),
        }
    }

    pub fn item_id(&self, service: Service, offset: u32) -> u32 {
        if service == AnimeTracker && self.split() && offset == self.tracked() {
            SECOND_PART
        } else {
            offset + 1
        }
    }

    pub fn entry(&self, service: Service, id: u32) -> Option<Entry> {
        let extra = self.is_split_part(service, id);
        let maximum = if service == MediaServer {
            self.length(service)
        } else {
            self.pairs()
        };
        if id == 0 || (!extra && id > maximum) {
            return None;
        }
        let work = self.work(service, id);
        let mut title = work.map_or_else(|| self.title(id), |work| work.title.clone());
        let year = work.map_or_else(|| self.year(id), |work| work.year);
        let mut scale = 1;
        let units = work.map_or(24, |work| work.units);
        let mut status = "active";
        let mut passes = 0;
        let mut progress = match service {
            TvTracker => {
                if id == 1 {
                    15
                } else {
                    3 + (self.random(id) % 18) as u32
                }
            }
            AnimeTracker => {
                if id == 1 {
                    2
                } else {
                    1
                }
            }
            MediaServer if work?.details.kind == "episode" => u32::from(id <= 16),
            MediaServer => {
                if id.is_multiple_of(3) {
                    units
                } else {
                    0
                }
            }
            BookTracker | GameTracker => (self.random(id) % 20) as u32,
        };
        match service {
            TvTracker | AnimeTracker if id == 2 && self.includes(Scenario::Repeats) => {
                passes = 1;
                (status, progress) = if service == TvTracker {
                    ("repeating", 2)
                } else {
                    ("completed", units)
                };
            }
            TvTracker | AnimeTracker if id == 3 && self.includes(Scenario::Fractional) => {
                (scale, progress) = if service == TvTracker {
                    (3, 10)
                } else {
                    (100, 175)
                };
            }
            BookTracker => {
                if work.is_none() {
                    title += " \u{b7} Illustrated edition";
                }
                scale = 4;
                progress = progress.min(units - 1) * scale;
            }
            GameTracker => title += " \u{b7} Expedition",
            TvTracker => progress = progress.min(units - 1),
            _ => {}
        }
        let reference = match (service, work.and_then(|w| w.anilist)) {
            (AnimeTracker, Some(key)) => format!("co.anilist://media/{key}"),
            _ => service.native_reference(id),
        };
        Some(Entry {
            id,
            reference,
            title,
            scale,
            total: units * scale,
            year,
            details: work.map(|work| work.details.clone()),
            color: self.color(id),
            tracked: (extra || service == MediaServer || id <= self.tracked())
                && !(service == AnimeTracker && id == 4 && self.includes(Scenario::Missing)),
            progress,
            status: status.into(),
            passes,
            rating: Some(if service == AnimeTracker { 60 } else { 8 }),
            listed: match service {
                TvTracker => matches!(id, 3 | 6),
                AnimeTracker => matches!(id, 2 | 6),
                BookTracker | GameTracker => id.is_multiple_of(3),
                MediaServer => true,
            },
            note: match (service, id) {
                (TvTracker, 3) => "Watch the end credits.\nThere's a scene after the music stops.",
                (AnimeTracker, 3) => "Revisit the opening scene.",
                (TvTracker, 6) => "Recommended by Sam for movie night.",
                (BookTracker, 1) => "Try the recipes in the first volume.",
                (GameTracker, 1) => "Return to the lighthouse with the brass key.",
                _ => "",
            }
            .into(),
            revision: 0,
        })
    }

    pub(crate) fn is_split_part(&self, service: Service, id: u32) -> bool {
        service == AnimeTracker && id == SECOND_PART && self.split()
    }

    fn random(&self, id: u32) -> u64 {
        let mut n = self
            .seed
            .wrapping_add(u64::from(id).wrapping_mul(0x9e3779b97f4a7c15));
        n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
        n ^ (n >> 31)
    }
}

/// A page of the demo history as entry IDs with the time each was finished, and the first ID of
/// the next page.
pub fn history(first: u32, limit: usize, since: Option<i64>) -> (Vec<(u32, i64)>, Option<u32>) {
    let mut events = (first..=6)
        .map(|id| (id, 1_735_689_600 + 86_400 * i64::from(id)))
        .filter(|(_, time)| since.is_none_or(|since| *time >= since))
        .collect::<Vec<_>>();
    let next = events.get(limit).map(|(id, _)| *id);
    events.truncate(limit);
    (events, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_pages_are_filtered_before_they_are_cut() {
        let ids = |first, since| {
            let (events, next) = history(first, 2, since);
            (
                events.into_iter().map(|(id, _)| id).collect::<Vec<_>>(),
                next,
            )
        };
        let since = Some(1_735_689_601 + 3 * 86_400);
        assert_eq!(ids(1, None), (vec![1, 2], Some(3)));
        assert_eq!(ids(1, since), (vec![4, 5], Some(6)));
        assert_eq!(ids(6, since), (vec![6], None));
    }
}
