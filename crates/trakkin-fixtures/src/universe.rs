use serde::{Deserialize, Serialize};

use crate::{SECOND_PART, Scenario, Service, Universe};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Entry {
    pub id: u32,
    pub title: String,
    pub year: u32,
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
    fn random(&self, id: u32) -> u64 {
        let mut n = self
            .seed
            .wrapping_add(u64::from(id).wrapping_mul(0x9e3779b97f4a7c15));
        n = (n ^ (n >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        n = (n ^ (n >> 27)).wrapping_mul(0x94d049bb133111eb);
        n ^ (n >> 31)
    }

    pub fn title(&self, id: u32) -> String {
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
            Service::MediaServer => 25,
            Service::AnimeTracker => self.tracked() + u32::from(self.split()),
            _ => self.tracked(),
        }
    }

    pub fn item_id(&self, service: Service, offset: u32) -> u32 {
        if service == Service::AnimeTracker && self.split() && offset == self.tracked() {
            SECOND_PART
        } else {
            offset + 1
        }
    }

    pub(crate) fn is_split_part(&self, service: Service, id: u32) -> bool {
        service == Service::AnimeTracker && id == SECOND_PART && self.split()
    }

    pub fn entry(&self, service: Service, id: u32) -> Option<Entry> {
        use Service::*;

        let extra = self.is_split_part(service, id);
        let maximum = if service == MediaServer {
            self.length(service)
        } else {
            self.pairs()
        };
        if id == 0 || (!extra && id > maximum) {
            return None;
        }
        let work = if extra || service == MediaServer {
            1
        } else {
            id
        };
        let mut title = self.title(work);
        let mut scale = 1;
        let mut units = 24;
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
            MediaServer => u32::from(id > 1 && id <= 16),
            BookTracker | GameTracker => (self.random(id) % 20) as u32,
        };
        match service {
            MediaServer if id > 1 => {
                units = 1;
                title = format!("Episode {} \u{b7} {}", id - 1, self.title(id + 7));
            }
            AnimeTracker if work == 1 && self.split() => {
                units = 12;
                title += if extra {
                    " \u{b7} Part II"
                } else {
                    " \u{b7} Part I"
                };
            }
            TvTracker | AnimeTracker if id == 2 && self.includes(Scenario::Repeats) => {
                passes = 1;
                (status, progress) = if service == TvTracker {
                    ("repeating", 2)
                } else {
                    ("completed", 24)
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
                title += " \u{b7} Illustrated edition";
                scale = 4;
                progress *= scale;
            }
            GameTracker => title += " \u{b7} Expedition",
            _ => {}
        }
        Some(Entry {
            id,
            title,
            scale,
            total: units * scale,
            year: self.year(work),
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
                (BookTracker, 1) => "Compare the maps at the front and back.",
                (GameTracker, 1) => "Return to the lighthouse with the brass key.",
                _ => "",
            }
            .into(),
            revision: 0,
        })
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
