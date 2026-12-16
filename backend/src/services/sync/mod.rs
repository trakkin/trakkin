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
    ContentEvidence, Contributor, MembershipRoute, Policy, PolicyDraft, PreviewRequest,
    ProgressCounting, ProposedWrite, Resolver, Rules, Selected, Selection, policy_contract,
    validate_routes,
};
pub use engine::{Edit, SyncService};
pub use findings::{FindingKind, FindingSummary, Findings};
pub use planner::plan;
pub use preview::PreviewService;
pub(crate) use preview::replay;

use serde::Serialize;
use uuid::Uuid;

use crate::models::sync::{WriteEffects, policy, routes, same_values};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub writes: Vec<ProposedWrite>,
    pub findings: Findings,
    #[serde(skip)]
    pub(crate) evidence: Option<ContentEvidence>,
}

pub async fn edit_evidence(
    store: &crate::storage::catalog::CatalogStore,
    user_id: Uuid,
    source: Uuid,
) -> Result<ContentEvidence, crate::error::ApplicationError> {
    let basis = store.basis(user_id, &[source], &[]).await?;
    Ok(ContentEvidence::from_basis(basis))
}

#[cfg(test)]
mod tests;
