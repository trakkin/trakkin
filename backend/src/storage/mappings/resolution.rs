use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use sqlx::PgConnection;
use trakkin_mappings_language::{Meaning, Polarity, resolve};

use super::{
    ApplicationError, MAX_BATCH, database_error,
    neighborhood::{self, Group, MAX_CLAIMS},
    records,
};
use crate::models::mappings::{ItemMapping, ResolvedMappings};

const MAX_COMPARISONS: usize = 200_000;
const MAX_DIAGNOSTICS: usize = 100;
const MAX_CHECKPOINTS: usize = 4096;

#[derive(Default)]
pub(super) struct ComponentCache(Mutex<BTreeMap<[u8; 32], Arc<Component>>>);

#[derive(Default)]
pub(super) struct Component {
    matches: BTreeMap<String, Vec<MappingMatch>>,
    denials: Vec<Meaning>,
    diagnostics: Vec<String>,
    unavailable: BTreeSet<String>,
}

#[derive(Clone)]
struct MappingMatch {
    mapping_id: String,
    meaning: Arc<Meaning>,
}

pub struct ContentMappings {
    pub revision: String,
    pub meanings: Vec<Arc<Meaning>>,
    pub denials: Vec<Meaning>,
    pub diagnostics: Vec<String>,
    pub unavailable: BTreeSet<String>,
}

impl ComponentCache {
    fn get(&self, group: &Group) -> Option<Arc<Component>> {
        self.0.lock().unwrap().get(&group.key).cloned()
    }

    fn save(&self, group: &Group, result: Component) {
        if group.bytes <= 4096 && group.claims.len() <= 16 {
            let mut cache = self.0.lock().unwrap();
            if cache.len() >= MAX_CHECKPOINTS {
                cache.pop_first();
            }
            cache.insert(group.key, Arc::new(result));
        }
    }
}

impl Component {
    pub(super) async fn load(
        connection: &mut PgConnection,
        references: &[String],
        cache: Option<&ComponentCache>,
        max_claims: usize,
    ) -> Result<Self, ApplicationError> {
        let mut output = Self::default();
        let mut remaining = references.iter().cloned().collect::<BTreeSet<_>>();
        while !remaining.is_empty() {
            let seeds = (0..MAX_BATCH)
                .filter_map(|_| remaining.pop_first())
                .collect::<Vec<_>>();
            let mut stack = vec![seeds];
            while let Some(mut roots) = stack.pop() {
                roots.retain(|root| {
                    !output.matches.contains_key(root) && !output.unavailable.contains(root)
                });
                if roots.is_empty() {
                    continue;
                }
                let groups = neighborhood::discover(connection, &roots, max_claims).await?;
                let Some(groups) = groups else {
                    if roots.len() > 1 {
                        stack.push(roots.split_off(roots.len() / 2));
                        stack.push(roots);
                    } else {
                        output.isolate(roots);
                    }
                    continue;
                };
                let mut pending = Vec::new();
                let mut bytes = 0;
                for group in groups {
                    for root in &group.roots {
                        remaining.remove(root);
                    }
                    if group.oversized() {
                        output.isolate(group.roots);
                        continue;
                    }
                    if let Some(resolved) = cache.and_then(|cache| cache.get(&group)) {
                        output.append(&resolved);
                        continue;
                    }
                    if bytes + group.bytes > neighborhood::MAX_DOCUMENT_BYTES {
                        output.load_documents(connection, &pending, cache).await?;
                        pending.clear();
                        bytes = 0;
                    }
                    bytes += group.bytes;
                    pending.push(group);
                }
                output.load_documents(connection, &pending, cache).await?;
            }
        }
        Ok(output)
    }

    async fn load_documents(
        &mut self,
        connection: &mut PgConnection,
        groups: &[Group],
        cache: Option<&ComponentCache>,
    ) -> Result<(), ApplicationError> {
        let claims = groups
            .iter()
            .flat_map(|group| &group.claims)
            .collect::<Vec<_>>();
        let mut documents = BTreeMap::new();
        for batch in claims.chunks(MAX_BATCH) {
            let bodies = sqlx::query_scalar::<_, Vec<u8>>(
                r#"
SELECT substr(b.content, e.start_byte + 1, e.bytes) AS body
FROM
    unnest($1::int[], $2::int[], $3::int[]) WITH ORDINALITY
        AS e (shard_id, start_byte, bytes, position)
JOIN mapping_shards b ON b.id = e.shard_id
ORDER BY e.position
"#,
            )
            .bind(batch.iter().map(|c| c.shard).collect::<Vec<_>>())
            .bind(batch.iter().map(|c| c.start).collect::<Vec<_>>())
            .bind(batch.iter().map(|c| c.bytes).collect::<Vec<_>>())
            .fetch_all(&mut *connection)
            .await
            .map_err(database_error)?;
            for (claim, body) in batch.iter().zip(bodies) {
                if let Ok(text) = String::from_utf8(body) {
                    documents.insert(claim.id.clone(), text);
                }
            }
        }
        for group in groups {
            let Some(resolved) = Self::resolve(group, &documents) else {
                self.isolate(group.roots.iter().cloned());
                continue;
            };
            self.append(&resolved);
            if let Some(cache) = cache {
                cache.save(group, resolved);
            }
        }
        Ok(())
    }

    fn resolve(group: &Group, documents: &BTreeMap<String, String>) -> Option<Self> {
        let mut candidates = Vec::with_capacity(group.claims.len());
        for claim in &group.claims {
            let (record, meaning) = records::evaluate_stored(documents.get(&claim.id)?).ok()?;
            if records::mapping_id(&record.assertion_id()) != claim.id
                || records::endpoints(&record) != claim.endpoints
            {
                return None;
            }
            candidates.push((claim.priority, meaning));
        }
        let result = resolve(candidates, MAX_COMPARISONS).ok()?;
        let mut component = Self::default();
        for index in result.disputed.into_iter().take(MAX_DIAGNOSTICS) {
            component.diagnostics.push(format!(
                "Conflicting mappings at the same source priority: {}",
                group.claims[index].id
            ));
        }
        for (claim, meaning) in group.claims.iter().zip(result.effective) {
            let Some(meaning) = meaning else { continue };
            if meaning.operator.polarity == Polarity::Reject {
                component.denials.push(meaning);
                continue;
            }
            let relation = MappingMatch {
                mapping_id: claim.id.clone(),
                meaning: Arc::new(meaning),
            };
            for reference in &claim.endpoints {
                component
                    .matches
                    .entry(reference.clone())
                    .or_default()
                    .push(relation.clone());
            }
        }
        Some(component)
    }

    fn isolate(&mut self, roots: impl IntoIterator<Item = String>) {
        let mut roots = roots.into_iter();
        if let Some(root) = roots.next() {
            if self.diagnostics.len() < MAX_DIAGNOSTICS {
                self.diagnostics.push(format!("Mapping component at {root} exceeds its budget or could not be verified; no decisions allowed."));
            }
            self.unavailable.insert(root);
            self.unavailable.extend(roots);
        }
    }

    fn append(&mut self, component: &Self) {
        self.diagnostics.extend(
            component
                .diagnostics
                .iter()
                .take(MAX_DIAGNOSTICS.saturating_sub(self.diagnostics.len()))
                .cloned(),
        );
        self.denials.extend(component.denials.iter().cloned());
        self.matches.extend(
            component
                .matches
                .iter()
                .map(|(key, relations)| (key.clone(), relations.clone())),
        );
    }

    pub(super) async fn content(
        connection: &mut PgConnection,
        roots: &[String],
        cache: Option<&ComponentCache>,
    ) -> Result<ContentMappings, ApplicationError> {
        let revision = sqlx::query_scalar("SELECT revision FROM mapping_evaluation")
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
        let component = Self::load(connection, roots, cache, MAX_CLAIMS).await?;
        let meanings = component
            .matches
            .into_values()
            .flatten()
            .map(|matched| (matched.mapping_id, matched.meaning))
            .collect::<BTreeMap<_, _>>()
            .into_values()
            .collect();
        Ok(ContentMappings {
            revision,
            meanings,
            denials: component.denials,
            diagnostics: component.diagnostics,
            unavailable: component.unavailable,
        })
    }

    pub(super) fn units(self, references: Vec<String>, fingerprint: String) -> ResolvedMappings {
        ResolvedMappings {
            fingerprint,
            units: references
                .into_iter()
                .map(|unit_key| ItemMapping {
                    mapping_ids: self
                        .matches
                        .get(&unit_key)
                        .into_iter()
                        .flatten()
                        .map(|matched| matched.mapping_id.clone())
                        .collect(),
                    unit_key,
                })
                .collect(),
            diagnostics: self.diagnostics,
        }
    }
}

#[cfg(all(test, feature = "embedded-database"))]
mod tests {
    use crate::{
        models::mappings::SaveMappingRequest, storage::mappings::MappingStore,
        testing::TestDatabase,
    };

    use super::*;

    #[tokio::test]
    async fn an_oversized_component_leaves_the_others_resolvable() {
        let database = TestDatabase::create().await;
        let directory = database.path().join("mappings");
        let store = MappingStore::open(database.pool.clone(), &directory).await;
        let store = store.unwrap();
        let hub = (1..=4).map(|id| format!("hub://1 <=> a://{id}"));
        let records = hub.chain(["b://1 <=> c://1".into()]).collect::<Vec<_>>();
        let command = SaveMappingRequest {
            expected_fingerprint: store.state().await.unwrap().fingerprint,
            record: records.join("\n\n"),
            replaces: None,
        };
        store.save(command).await.unwrap();

        let references = ["hub://1", "b://1"].map(String::from);
        let mut connection = database.pool.acquire().await.unwrap();
        for (max_claims, oversized) in [(4, false), (3, true)] {
            let component = Component::load(&mut connection, &references, None, max_claims);
            let component = component.await.unwrap();
            assert_eq!(component.matches["b://1"].len(), 1);
            assert_eq!(component.unavailable.contains("hub://1"), oversized);
            assert_eq!(component.diagnostics.len(), usize::from(oversized));
        }
    }
}
