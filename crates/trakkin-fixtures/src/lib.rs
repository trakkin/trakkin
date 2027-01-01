pub mod art;
mod catalog;
#[cfg(feature = "corpus")]
pub mod corpus;
#[cfg(feature = "services")]
pub mod git;
mod openapi;
#[cfg(feature = "services")]
pub mod registry;
pub mod sandbox;
mod scenarios;
mod universe;
#[cfg(feature = "services")]
pub mod upstream;

pub use catalog::Details;
pub use openapi::assert_openapi;
pub use scenarios::{Options, Scenario, Size, Universe};
pub use universe::{Change, ChangeKind, Entry, Page, history};

use std::fmt;

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

pub const MAINTAINER: &str = "Elias";
pub const SERVICES: [Service; 4] = [
    Service::TvTracker,
    Service::AnimeTracker,
    Service::MediaServer,
    Service::BookTracker,
];
pub const SECOND_PART: u32 = 10_000_001;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Service {
    #[value(name = "simkl")]
    TvTracker,
    #[value(name = "anilist")]
    AnimeTracker,
    #[value(name = "jellyfin")]
    MediaServer,
    #[value(name = "myanimelist")]
    BookTracker,
    #[value(skip)]
    GameTracker,
}

impl fmt::Display for Service {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TvTracker => "TV Tracker",
            Self::AnimeTracker => "Anime Tracker",
            Self::MediaServer => "Media Server",
            Self::BookTracker => "Book Tracker",
            Self::GameTracker => "Game Tracker",
        })
    }
}

impl Service {
    pub const fn provider_id(self) -> &'static str {
        match self {
            Self::TvTracker => "dev.trakkin.simkl",
            Self::AnimeTracker => "dev.trakkin.anilist",
            Self::MediaServer => "dev.trakkin.jellyfin",
            Self::BookTracker => "dev.trakkin.myanimelist",
            Self::GameTracker => self.id(),
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::TvTracker => "example.tv-tracker",
            Self::AnimeTracker => "example.anime-tracker",
            Self::MediaServer => "example.media-server",
            Self::BookTracker => "example.book-tracker",
            Self::GameTracker => "example.game-tracker",
        }
    }

    pub fn slug(self) -> &'static str {
        self.id().strip_prefix("example.").unwrap()
    }

    pub fn kind(self) -> &'static str {
        match self {
            Self::BookTracker => "book",
            Self::GameTracker => "game",
            _ => "series",
        }
    }

    pub fn color(self) -> u32 {
        match self {
            Self::TvTracker => 0x1040_4080,
            Self::AnimeTracker => 0x1040_80c0,
            Self::MediaServer => 0x1080_a020,
            Self::BookTracker => 0x1020_a0c0,
            Self::GameTracker => 0x10c0_40a0,
        }
    }

    pub fn reference(self, id: u32) -> String {
        let kind = if self == Self::MediaServer && catalog::movie(id) {
            "movie"
        } else {
            self.kind()
        };
        format!("{}://{kind}/{id}", self.id())
    }

    pub fn axis(self) -> &'static str {
        match self {
            Self::BookTracker => "chapter",
            Self::GameTracker => "level",
            _ => "episode",
        }
    }

    pub fn rating_max(self) -> u32 {
        if self == Self::AnimeTracker { 100 } else { 10 }
    }
}
