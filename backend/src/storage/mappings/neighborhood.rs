use std::collections::{BTreeMap, BTreeSet};

use sqlx::PgConnection;

use super::{ApplicationError, MAXIMUM_BATCH, database_error};

pub(super) struct Claim {
    pub id: String,
    pub priority: i64,
    pub endpoints: BTreeSet<String>,
}

pub(super) struct Group {
    pub claims: Vec<Claim>,
    pub roots: BTreeSet<String>,
}

pub(super) async fn discover(
    connection: &mut PgConnection,
    roots: &[String],
) -> Result<Vec<Group>, ApplicationError> {
    let mut pending = roots.iter().cloned().collect::<BTreeSet<_>>();
    let mut seen = pending.clone();
    let mut claims = BTreeMap::<String, Claim>::new();
    while !pending.is_empty() {
        let wave = std::mem::take(&mut pending).into_iter().collect::<Vec<_>>();
        for batch in wave.chunks(MAXIMUM_BATCH) {
            let ids = sqlx::query_scalar::<_, String>(
                r#"
SELECT DISTINCT e.claim_id
FROM unnest($1::text[]) requested (reference)
JOIN mapping_endpoints e
    ON
        e.reference_hash = mapping_reference_hash(requested.reference)
        AND e.reference = requested.reference
JOIN mapping_claims USING (source_id, claim_id)
"#,
            )
            .bind(batch)
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?;
            let added = ids
                .into_iter()
                .filter(|id| !claims.contains_key(id))
                .collect::<Vec<_>>();
            for ids in added.chunks(MAXIMUM_BATCH) {
                let rows = sqlx::query_as::<_, (String, i64, String)>(
                    r#"
SELECT
    c.claim_id, s.priority, e.reference
FROM mapping_claims c
JOIN mapping_origins o USING (source_id, claim_id)
JOIN mapping_endpoints e USING (source_id, claim_id)
JOIN mapping_sources s ON s.id = c.source_id
WHERE c.claim_id = any($1) AND NOT o.blocked
"#,
                )
                .bind(ids)
                .fetch_all(&mut *connection)
                .await
                .map_err(database_error)?;
                for (id, priority, root) in rows {
                    if seen.insert(root.clone()) {
                        pending.insert(root.clone());
                    }
                    claims
                        .entry(id.clone())
                        .or_insert_with(|| Claim {
                            id,
                            priority,
                            endpoints: BTreeSet::new(),
                        })
                        .endpoints
                        .insert(root);
                }
            }
        }
    }
    Ok(partition(claims))
}

fn partition(mut claims: BTreeMap<String, Claim>) -> Vec<Group> {
    let mut adjacent = BTreeMap::<String, Vec<String>>::new();
    for (id, claim) in &claims {
        for root in &claim.endpoints {
            adjacent.entry(root.clone()).or_default().push(id.clone());
        }
    }
    let mut groups = Vec::new();
    while let Some((root, _)) = adjacent.first_key_value() {
        let mut pending = vec![root.clone()];
        let mut roots = BTreeSet::new();
        let mut connected = Vec::new();
        while let Some(root) = pending.pop() {
            let Some(ids) = adjacent.remove(&root) else {
                continue;
            };
            roots.insert(root);
            for id in ids {
                if let Some(claim) = claims.remove(&id) {
                    pending.extend(claim.endpoints.iter().cloned());
                    connected.push(claim);
                }
            }
        }
        connected
            .sort_unstable_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.id.cmp(&b.id)));
        groups.push(Group {
            claims: connected,
            roots,
        });
    }
    groups
}
