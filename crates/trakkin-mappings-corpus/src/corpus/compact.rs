use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound,
};

use trakkin_mappings_language::{Digest, Record};

use super::{
    Corpus, read_blob,
    shards::{ShardBlobs, all_shards, blobs_at, changed_shards, shard_records},
    snapshot::{Evaluated, evaluate_assertion},
};
use crate::{
    Commit, DISCOVERED, Error, Manifest, Result,
    git::Blob,
    layout::{MANIFEST_PATH, MAX_SHARD_BYTES},
};

// Beyond these, reading the whole revision is faster than comparing it with the indexed one.
const MAX_CHANGED_PATHS: usize = 4096;
const MAX_COMPARED_BYTES: usize = 64 * 1024 * 1024;
const MAX_EDITS: usize = 16_384;

/// The text of a shard and its records by assertion ID.
type ShardRecords = (String, Vec<(Digest, Record)>);

pub struct CompactRevision {
    target: Commit,
    base: Option<Commit>,
    manifest: Manifest,
    shards: BTreeMap<String, Blob>,
    edits: Option<CompactEdits>,
}

#[derive(Default)]
pub struct CompactEdits {
    pub removed: Vec<(Digest, String, Digest)>,
    pub added: BTreeMap<String, BTreeSet<Digest>>,
    pub metadata: Vec<MetadataEdit>,
}

pub struct MetadataEdit {
    pub id: Digest,
    pub path: String,
    pub before: Digest,
    pub after: Digest,
    pub source: String,
    pub discovered: bool,
}

impl CompactRevision {
    pub fn target(&self) -> &Commit {
        &self.target
    }

    pub fn base(&self) -> Option<&Commit> {
        self.base.as_ref()
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn edits(&self) -> Option<&CompactEdits> {
        self.edits.as_ref()
    }

    pub fn paths_after(&self, cursor: Option<String>) -> impl Iterator<Item = &String> {
        self.shards
            .range((
                cursor.map_or(Bound::Unbounded, Bound::Excluded),
                Bound::Unbounded,
            ))
            .map(|(path, _)| path)
    }

    pub fn is_full(&self) -> bool {
        self.base.is_none()
    }

    pub fn changed_ids(&self) -> Option<Vec<Digest>> {
        let edits = self.edits.as_ref()?;
        Some(
            edits
                .removed
                .iter()
                .map(|(id, _, _)| id)
                .chain(edits.added.values().flatten())
                .chain(edits.metadata.iter().map(|record| &record.id))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .cloned()
                .collect(),
        )
    }
}

impl CompactEdits {
    fn len(&self) -> usize {
        let added: usize = self.added.values().map(BTreeSet::len).sum();
        self.removed.len() + added + self.metadata.len()
    }

    fn compare(&mut self, path: &str, before: ShardRecords, after: ShardRecords) -> Result<()> {
        let (before, previous) = before;
        let (after, records) = after;
        let mut previous: BTreeMap<_, _> = previous.into_iter().collect();
        for (id, record) in records {
            if let Some(previous) = previous.remove(&id) {
                if before[previous.span()] == after[record.span()] {
                    continue;
                }
                if previous.authored_statement() == record.authored_statement() {
                    record.check_rationale().map_err(Error::in_file(path))?;
                    self.metadata.push(MetadataEdit {
                        id,
                        path: path.into(),
                        before: previous.revision().clone(),
                        after: record.revision().clone(),
                        source: after[record.span()].into(),
                        discovered: record.metadata().annotation(DISCOVERED).is_some(),
                    });
                    continue;
                }
                self.removed
                    .push((id.clone(), path.into(), previous.revision().clone()));
            }
            self.added.entry(path.into()).or_default().insert(id);
        }
        self.removed.extend(
            previous
                .into_iter()
                .map(|(id, record)| (id, path.into(), record.revision().clone())),
        );
        Ok(())
    }
}

impl Corpus {
    pub fn compact_revision(
        &mut self,
        base: Option<&Commit>,
        staged: Option<&Commit>,
    ) -> Result<CompactRevision> {
        let tip = self.observe_head()?;
        let target = staged.unwrap_or(&tip);
        if target != &tip && !self.git.is_ancestor(target, &tip)? {
            return Err(Error::Rebuild(
                "staged revision is outside the configured ref history",
            ));
        }
        if let Some(base) = base
            && base != target
            && !self.git.is_ancestor(base, target)?
        {
            return Err(Error::Rebuild(
                "indexed revision is outside the configured ref history",
            ));
        }
        let manifest = self.read_manifest(target)?;
        let compared = match base {
            Some(base) => self.compare_revisions(&manifest, base, target)?,
            None => None,
        };
        let (base, shards, edits) = match compared {
            Some((shards, edits)) => (base.cloned(), shards, Some(edits)),
            None => (
                None,
                all_shards(&self.git, manifest.layout(), target)?,
                None,
            ),
        };
        Ok(CompactRevision {
            target: target.clone(),
            base,
            manifest,
            shards: shards
                .into_iter()
                .filter_map(|(path, blob)| Some((path, blob?)))
                .collect(),
            edits,
        })
    }

    pub fn read_compact_shard(
        &self,
        revision: &CompactRevision,
        path: &str,
    ) -> Result<(String, Vec<(Digest, Record)>)> {
        let blob = revision
            .shards
            .get(path)
            .ok_or_else(|| Error::Invalid(format!("unknown shard {path}")))?;
        self.compact_shard(&revision.manifest, path, blob)
    }

    pub fn compact_assertion(
        &self,
        revision: &CompactRevision,
        path: &str,
        text: &str,
        record: Record,
    ) -> Result<Evaluated> {
        evaluate_assertion(&revision.manifest, path, text, record)
    }

    /// Returns nothing if the whole revision should be read instead.
    fn compare_revisions(
        &self,
        manifest: &Manifest,
        base: &Commit,
        target: &Commit,
    ) -> Result<Option<(ShardBlobs, CompactEdits)>> {
        let paths = self.git.changes(base, target)?;
        if paths.len() > MAX_CHANGED_PATHS || paths.iter().any(|path| path == MANIFEST_PATH) {
            return Ok(None);
        }
        let shards = changed_shards(&self.git, manifest.layout(), target, &paths)?;
        let paths: Vec<_> = shards.keys().cloned().collect();
        let previous = blobs_at(&self.git, base, &paths)?;
        let is_large = |blobs: &mut dyn Iterator<Item = &Blob>| {
            blobs.map(|blob| blob.size).sum::<usize>() > MAX_COMPARED_BYTES
        };
        if is_large(&mut shards.values().flatten()) || is_large(&mut previous.values()) {
            return Ok(None);
        }
        let mut edits = CompactEdits::default();
        for (path, blob) in &shards {
            let read = |blob: Option<&Blob>| match blob {
                Some(blob) => self.compact_shard(manifest, path, blob),
                None => Ok(ShardRecords::default()),
            };
            edits.compare(path, read(previous.get(path))?, read(blob.as_ref())?)?;
            if edits.len() > MAX_EDITS {
                return Ok(None);
            }
        }
        Ok(Some((shards, edits)))
    }

    fn compact_shard(&self, manifest: &Manifest, path: &str, blob: &Blob) -> Result<ShardRecords> {
        let bytes = read_blob(&self.git, blob, MAX_SHARD_BYTES)?;
        let (text, records) = shard_records(manifest, path, &bytes)?;
        Ok((text.into(), records))
    }
}
