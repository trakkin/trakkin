mod acquire;
mod coverage;
mod delivery;
mod engine;
mod fields;
mod inputs;
mod planner;

pub use crate::models::sync::{
    Contributor, Policy, PolicyDraft, ProgressCounting, ProposedWrite, Resolver, Selected,
    Selection, SyncRequest, Unmatched, policy_contract, validate_routes,
};
pub use engine::SyncService;

use crate::models::sync::{policy, same_values};

#[derive(Debug, Default)]
pub struct Plan {
    pub writes: Vec<ProposedWrite>,
    pub unmatched: Vec<Unmatched>,
}

#[cfg(test)]
mod tests;
