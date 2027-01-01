use std::collections::{BTreeMap, BTreeSet};

use sha2::{Digest, Sha256};
use sqlx::PgConnection;

use super::{ApplicationError, database_error};

pub(super) const MAX_CLAIMS: usize = 100_000;
const MAX_REFERENCES: usize = 100_000;
const MAX_POSTINGS: usize = 300_000;
pub(super) const MAX_DOCUMENT_BYTES: i64 = 64 * 1024 * 1024;

pub(super) struct Claim {
    pub id: String,
    pub priority: i64,
    pub endpoints: BTreeSet<String>,
    pub bytes: i32,
    pub shard: i32,
    pub start: i32,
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

#[derive(sqlx::FromRow)]
struct Neighbor {
    digest: Vec<u8>,
    priority: i64,
    roots: Vec<String>,
    bytes: i32,
    shard_id: i32,
    start_byte: i32,
    version: String,
    blocked: bool,
}

pub(super) async fn discover(
    connection: &mut PgConnection,
    roots: &[String],
    max_claims: usize,
) -> Result<Option<Vec<Group>>, ApplicationError> {
    let mut pending = roots.to_vec();
    let mut seen = pending.iter().cloned().collect::<BTreeSet<_>>();
    let mut claims = BTreeMap::new();
    let mut postings = 0;
    while !pending.is_empty() {
        let wave = std::mem::take(&mut pending);
        for batch in wave.chunks(super::MAXIMUM_BATCH) {
            let rows = sqlx::query_as::<_, Neighbor>(
                r#"
SELECT DISTINCT ON (bucket, digest)
    digest, priority, roots, bytes, shard_id, start_byte, version, blocked
FROM unnest($1::text[]) AS refs (root)
JOIN mapping_candidates c ON mapping_has_root(c.roots, root)
WHERE c.enabled
ORDER BY bucket, digest, blocked DESC, priority
LIMIT $2
"#,
            )
            .bind(batch)
            .bind((max_claims + 1) as i64)
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?;
            if rows.len() > max_claims {
                return Ok(None);
            }
            for row in rows {
                if row.blocked {
                    continue;
                }
                let id = format!("v1:{}", hex::encode(row.digest));
                if claims.contains_key(&id) {
                    continue;
                }
                postings += row.roots.len();
                if claims.len() >= max_claims || postings > MAX_POSTINGS {
                    return Ok(None);
                }
                for reference in &row.roots {
                    if seen.insert(reference.clone()) {
                        pending.push(reference.clone());
                    }
                }
                if seen.len() > MAX_REFERENCES {
                    return Ok(None);
                }
                claims.insert(
                    id.clone(),
                    Claim {
                        id,
                        priority: row.priority,
                        bytes: row.bytes,
                        shard: row.shard_id,
                        start: row.start_byte,
                        revision: row.version,
                        endpoints: row.roots.into_iter().collect(),
                    },
                );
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
            bytes: connected.iter().map(|c| c.bytes as i64).sum(),
            key: hash.finalize().into(),
            claims: connected,
            roots,
        });
    }
    groups
}
