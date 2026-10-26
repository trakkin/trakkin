mod acquire;
mod content;
mod coverage;
mod delivery;
mod engine;
mod fields;
mod findings;
mod planner;
mod preview;

pub use crate::models::sync::{
    ContentEvidence, Contributor, MembershipRoute, Policy, PolicyDraft, PreviewRequest,
    ProgressCounting, ProposedWrite, Resolver, Rules, Selected, Selection, policy_contract,
    validate_routes,
};
pub use engine::SyncService;
pub use findings::{FindingKind, FindingSummary, Findings};
pub use planner::plan;
pub use preview::PreviewService;

use serde::Serialize;

use crate::models::sync::{WriteEffects, policy, routes, same_values};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub writes: Vec<ProposedWrite>,
    pub findings: Findings,
    #[serde(skip)]
    pub(crate) evidence: Option<ContentEvidence>,
}

#[cfg(test)]
mod tests;
