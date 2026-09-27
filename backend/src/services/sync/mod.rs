mod acquire;
mod coverage;
mod delivery;
mod engine;
mod fields;
mod findings;
mod inputs;
mod planner;

pub use crate::models::sync::{
    Contributor, Policy, PolicyDraft, ProgressCounting, ProposedWrite, Resolver, Selected,
    Selection, SyncRequest, policy_contract, validate_routes,
};
pub use engine::SyncService;
pub use findings::{FindingKind, FindingSummary, Findings};
pub use planner::plan;

use crate::models::sync::{policy, same_values};

#[derive(Debug)]
pub struct Plan {
    pub writes: Vec<ProposedWrite>,
    pub findings: Findings,
}

#[cfg(test)]
mod tests;
