use std::collections::BTreeSet;

use anyhow::{Result, ensure};
use clap::{Args, ValueEnum};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Scenario {
    Standard,
    Empty,
    Partial,
    Conflicts,
    Repeats,
    Fractional,
    Missing,
    Offline,
    Stale,
    Recovery,
    Updates,
    Editorial,
    Large,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Tiny,
    Small,
    Medium,
    Large,
    Massive,
}

#[derive(Clone, Debug, Default, Args)]
pub struct Options {
    #[arg(long, value_delimiter = ',')]
    pub scenario: Vec<Scenario>,
    #[arg(long)]
    pub seed: Option<u64>,
    #[arg(long)]
    pub size: Option<Size>,
    #[arg(long, help = "Discard only the local demo sandbox before starting")]
    pub reset: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct Universe {
    pub seed: u64,
    pub size: Size,
    scenarios: BTreeSet<Scenario>,
}

impl Size {
    fn counts(self) -> (u32, u32) {
        match self {
            Self::Tiny => (50, 8),
            Self::Small => (1_000, 75),
            Self::Medium => (25_000, 1_250),
            Self::Large => (250_000, 12_500),
            Self::Massive => (5_000_000, 25_000),
        }
    }
}

impl Options {
    pub fn universe(&self, saved: Option<&Universe>) -> Result<Universe> {
        let scenarios = if self.scenario.is_empty() {
            saved
                .map(|s| s.scenarios.clone())
                .unwrap_or_else(|| [Scenario::Standard].into())
        } else {
            self.scenario.iter().copied().collect()
        };
        ensure!(
            scenarios.len() == 1 || !scenarios.contains(&Scenario::Empty),
            "empty cannot be combined with other scenarios"
        );
        let size = self.size.or(saved.map(|s| s.size)).unwrap_or(
            if scenarios.contains(&Scenario::Large) {
                Size::Large
            } else {
                Size::Small
            },
        );
        Ok(Universe {
            seed: self.seed.or(saved.map(|s| s.seed)).unwrap_or(42),
            size,
            scenarios,
        })
    }
}

impl Universe {
    pub fn has(&self, scenario: Scenario) -> bool {
        self.scenarios.contains(&scenario)
    }

    pub fn pairs(&self) -> u32 {
        if self.has(Scenario::Empty) {
            0
        } else {
            self.size.counts().0
        }
    }

    pub fn tracked(&self) -> u32 {
        if self.has(Scenario::Empty) {
            0
        } else {
            self.size.counts().1
        }
    }

    pub fn includes(&self, scenario: Scenario) -> bool {
        self.has(scenario)
            || (self.has(Scenario::Standard)
                && matches!(
                    scenario,
                    Scenario::Partial
                        | Scenario::Fractional
                        | Scenario::Repeats
                        | Scenario::Missing
                        | Scenario::Conflicts
                ))
    }
}
