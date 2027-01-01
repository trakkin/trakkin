mod acquire;
mod baselines;
mod content;
mod coverage;
mod delivery;
mod engine;
mod fields;
mod findings;
mod history;
mod planner;
mod preview;
mod recovery;
mod removals;

pub use crate::models::sync::{
    Channel, ChannelRule, ContentEvidence, Contributor, Edit, FindingKind, FindingSummary,
    Findings, MembershipRoute, Plan, Policy, PolicyDraft, ProgressCounting, ProposedWrite,
    Resolver, Route, Rules, policy_contract, validate_routes,
};
pub use engine::SyncService;
pub use planner::plan;
pub use preview::PreviewService;
pub(crate) use preview::replay;

use uuid::Uuid;

use crate::models::sync::{WriteEffects, policy, routes, same_values};

pub async fn edit_evidence(
    store: &crate::storage::catalog::CatalogStore,
    user_id: Uuid,
    library_id: Uuid,
) -> Result<ContentEvidence, crate::error::ApplicationError> {
    let basis = store.basis(user_id, &[library_id], &[]).await?;
    Ok(ContentEvidence::from_basis(basis))
}

#[cfg(test)]
mod tests;
