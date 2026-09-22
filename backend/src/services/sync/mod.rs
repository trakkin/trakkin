mod delivery;
mod engine;
mod planner;

pub use crate::models::sync::{Contributor, ProposedWrite, Unmatched};
pub use engine::SyncService;

use crate::models::sync::same_values;

#[derive(Debug, Default)]
pub struct Plan {
    pub writes: Vec<ProposedWrite>,
    pub unmatched: Vec<Unmatched>,
}
