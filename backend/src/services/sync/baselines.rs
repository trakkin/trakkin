use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use super::{ContentEvidence, Policy, SyncService, engine::invalid, planner};
use crate::{
    error::ApplicationError,
    models::catalog::{Field, FieldValue},
    storage::catalog::Scope,
};

type Baselines = BTreeMap<(Uuid, String), BTreeMap<Field, FieldValue>>;

impl SyncService {
    pub(super) async fn lock_baselines(
        &self,
        user: Uuid,
        policies: &[Policy],
        destinations: &BTreeMap<Uuid, Vec<String>>,
        evidence: &mut ContentEvidence,
    ) -> Result<Baselines, ApplicationError> {
        let mut baselines = Baselines::new();
        let mut inputs = BTreeSet::new();
        let mut basis = evidence
            .basis
            .iter()
            .map(|row| (row.id, row.clone()))
            .collect::<BTreeMap<_, _>>();
        for policy in policies.iter().filter(|p| p.draft.enabled) {
            let request = &policy.draft.request;
            for &source in &request.destinations {
                let Some(roots) = destinations.get(&source) else {
                    continue;
                };
                let libraries = request
                    .sources
                    .iter()
                    .copied()
                    .chain([source])
                    .collect::<Vec<_>>();
                let captured = self
                    .preview
                    .capture_scope(user, request, &libraries, false, Scope::Related(roots))
                    .await?;
                if !evidence.mapping_revision.is_empty()
                    && evidence.mapping_revision != captured.mapping_revision
                {
                    return Err(invalid("Mappings changed during recovery planning."));
                }
                evidence.mapping_revision = captured.mapping_revision;
                evidence
                    .baseline_policies
                    .insert(policy.id, policy.revision);
                inputs.extend(request.sources.iter().copied());
                for row in captured.snapshot.basis {
                    if row.incomplete
                        || basis
                            .insert(row.id, row.clone())
                            .is_some_and(|prev| prev != row)
                    {
                        return Err(invalid(
                            "Source data is incomplete or has changed. Scan again or choose a permanent lock.",
                        ));
                    }
                }
                let values = planner::resolved_values(
                    request,
                    &captured.snapshot.items,
                    &captured.graph,
                    source,
                )?;
                captured.graph.checked()?;
                for (key, values) in values {
                    let entry = baselines.entry((source, key)).or_default();
                    for (field, value) in values {
                        if entry.insert(field, value).is_some() {
                            return Err(invalid(
                                "More than one policy sets this field. Choose a permanent lock.",
                            ));
                        }
                    }
                }
            }
        }
        evidence.inputs = inputs.into_iter().collect();
        evidence.basis = basis.into_values().collect();
        Ok(baselines)
    }
}
