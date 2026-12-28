use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};
use sqlx::PgConnection;

use super::{ApplicationError, MAXIMUM_BATCH, database_error};

const MAX_CLAIMS: usize = 100_000;
const MAX_REFERENCES: usize = 100_000;
const MAX_POSTINGS: usize = 300_000;
pub(super) const MAX_DOCUMENT_BYTES: i64 = 64 * 1024 * 1024;

pub(super) struct Claim {
    pub id: String,
    pub priority: i64,
    pub endpoints: BTreeSet<String>,
    bytes: i64,
    revision: String,
}

pub(super) struct Group {
    pub claims: Vec<Claim>,
    pub roots: BTreeSet<String>,
    pub bytes: i64,
    pub key: [u8; 32],
}

impl Group {
    pub fn oversized(&self) -> bool {
        self.bytes > MAX_DOCUMENT_BYTES
    }
}

pub(super) async fn discover(
    connection: &mut PgConnection,
    roots: &[String],
) -> Result<Option<Vec<Group>>, ApplicationError> {
    let mut pending = roots.iter().cloned().collect::<BTreeSet<_>>();
    let mut seen = pending.clone();
    let mut claims = BTreeMap::<String, Claim>::new();
    let mut postings = 0usize;
    while !pending.is_empty() {
        let wave = std::mem::take(&mut pending).into_iter().collect::<Vec<_>>();
        for batch in wave.chunks(MAXIMUM_BATCH) {
            let ids = sqlx::query_scalar::<_, String>(
                r#"
SELECT DISTINCT e.claim_id
FROM (
    SELECT reference, mapping_reference_hash(reference) AS reference_hash
    FROM unnest($1::text[]) AS roots (reference)
    ORDER BY reference_hash
) AS requested
JOIN mapping_endpoints e USING (reference_hash, reference)
JOIN mapping_claims USING (source_id, claim_id)
LIMIT 100001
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
            if claims.len() + added.len() > MAX_CLAIMS {
                return Ok(None);
            }
            for ids in added.chunks(MAXIMUM_BATCH) {
                let rows = sqlx::query_as::<_, (String, i64, String, i64, String)>(
                    r#"
SELECT
    c.claim_id, s.priority, o.xmin::text AS revision,
    octet_length(o.canonical_record)::bigint AS bytes, e.reference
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
                postings += rows.len();
                if postings > MAX_POSTINGS {
                    return Ok(None);
                }
                for (id, priority, revision, bytes, root) in rows {
                    if seen.insert(root.clone()) {
                        pending.insert(root.clone());
                    }
                    claims
                        .entry(id.clone())
                        .or_insert_with(|| Claim {
                            id,
                            priority,
                            revision,
                            bytes,
                            endpoints: BTreeSet::new(),
                        })
                        .endpoints
                        .insert(root);
                }
            }
            if seen.len() > MAX_REFERENCES {
                return Ok(None);
            }
        }
    }
    Ok(Some(partition(claims)))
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
        let mut hash = Sha256::new();
        for claim in &connected {
            hash.update(claim.priority.to_le_bytes());
            hash.update(claim.id.as_bytes());
            hash.update(claim.revision.as_bytes());
            for endpoint in &claim.endpoints {
                hash.update(endpoint.as_bytes());
                hash.update([0]);
            }
        }
        groups.push(Group {
            bytes: connected.iter().map(|c| c.bytes).sum(),
            key: hash.finalize().into(),
            claims: connected,
            roots,
        });
    }
    groups
}
