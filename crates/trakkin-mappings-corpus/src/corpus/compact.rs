use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::{Digest, Record};

use super::{Corpus, Evaluated, evaluate_assertion, ordered_shard_records, parse_shard};
use crate::{
    Commit, Error, Manifest, Result,
    git::Blob,
    layout::{MAX_ANCILLARY, MAX_SHARD, PathKind},
};

pub struct CompactRevision {
    pub(crate) target: Commit,
    pub(crate) base: Option<Commit>,
    pub(crate) manifest: Manifest,
    pub(crate) shards: BTreeMap<String, Blob>,
    pub(crate) edits: Option<CompactEdits>,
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
                cursor.map_or(std::ops::Bound::Unbounded, std::ops::Bound::Excluded),
                std::ops::Bound::Unbounded,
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

impl Corpus {
    pub fn compact_revision(
        &mut self,
        base: Option<&Commit>,
        staged: Option<&Commit>,
    ) -> Result<CompactRevision> {
        let tip = self.observe_head()?;
        let target = staged.cloned().unwrap_or(tip.clone());
        if target != tip && !self.git.is_ancestor(&target, &tip)? {
            return Err(Error::Rebuild(
                "staged revision is outside the configured ref history",
            ));
        }
        if let Some(base) = base
            && base != &target
            && !self.git.is_ancestor(base, &target)?
        {
            return Err(Error::Rebuild(
                "indexed revision is outside the configured ref history",
            ));
        }
        let manifest = self.read_manifest(&target)?;
        let mut base = base.cloned();
        let mut paths = if let Some(base) = &base {
            self.git.changes(base, &target)?
        } else {
            Vec::new()
        };
        if paths.len() > 4096 || paths.iter().any(|path| path == "manifest.toml") {
            base = None;
            paths.clear();
        }
        let tree = if base.is_none() {
            self.git.tree(&target, &[])?
        } else {
            let mut tree = Vec::new();
            for batch in paths.chunks(64) {
                tree.extend(
                    self.git
                        .tree(&target, batch)?
                        .into_iter()
                        .filter(|(path, _)| batch.contains(path)),
                );
            }
            let directories: BTreeSet<_> = paths
                .iter()
                .filter(|path| matches!(manifest.layout().classify(path), Ok(PathKind::Shard)))
                .filter_map(|path| path.rsplit_once('/').map(|(dir, _)| dir.to_owned()))
                .collect();
            for batch in directories.into_iter().collect::<Vec<_>>().chunks(32) {
                let siblings = self.git.tree(&target, batch)?;
                manifest
                    .layout()
                    .check_leaves(siblings.iter().map(|(path, _)| path.as_str()))?;
            }
            tree
        };
        if base.is_some()
            && tree
                .iter()
                .fold(0usize, |total, (_, blob)| total.saturating_add(blob.size))
                > 64 * 1024 * 1024
        {
            return self.compact_revision(None, Some(&target));
        }
        if base.is_none() {
            manifest
                .layout()
                .check_leaves(tree.iter().map(|(path, _)| path.as_str()))?;
        }
        let mut shards = BTreeMap::new();
        for (path, blob) in tree {
            match manifest.layout().classify(&path)? {
                PathKind::Shard => {
                    if blob.size > MAX_SHARD {
                        return Err(Error::Limit("Git shard bytes"));
                    }
                    shards.insert(path, blob);
                }
                PathKind::Other if blob.size > MAX_ANCILLARY => {
                    return Err(Error::Limit("ancillary blob size"));
                }
                PathKind::Manifest | PathKind::Other => {}
            }
        }
        paths.retain(|path| matches!(manifest.layout().classify(path), Ok(PathKind::Shard)));
        let edits = if let Some(base) = &base {
            let Some(edits) = self.compact_edits(&manifest, base, &paths, &shards)? else {
                return self.compact_revision(None, Some(&target));
            };
            Some(edits)
        } else {
            None
        };
        Ok(CompactRevision {
            target,
            base,
            manifest,
            shards,
            edits,
        })
    }

    fn compact_edits(
        &self,
        manifest: &Manifest,
        base: &Commit,
        paths: &[String],
        target: &BTreeMap<String, Blob>,
    ) -> Result<Option<CompactEdits>> {
        let mut edits = CompactEdits::default();
        let mut bytes = 0usize;
        let mut added = 0usize;
        for paths in paths.chunks(64) {
            let old: BTreeMap<_, _> = self
                .git
                .tree(base, paths)?
                .into_iter()
                .filter(|(path, _)| paths.contains(path))
                .collect();
            for path in paths {
                bytes = bytes.saturating_add(old.get(path).map_or(0, |blob| blob.size));
                if bytes > 64 * 1024 * 1024 {
                    return Ok(None);
                }
                let (before, records) = if let Some(blob) = old.get(path) {
                    self.compact_shard(manifest, path, blob)?
                } else {
                    (String::new(), Vec::new())
                };
                let mut records: BTreeMap<_, _> = records.into_iter().collect();
                if let Some(blob) = target.get(path) {
                    let (after, incoming) = self.compact_shard(manifest, path, blob)?;
                    for (id, record) in incoming {
                        if let Some(previous) = records.remove(&id) {
                            if before[previous.span()] == after[record.span()] {
                                continue;
                            }
                            if previous.authored_statement() == record.authored_statement() {
                                record
                                    .check_rationale()
                                    .map_err(|diagnostic| Error::Language {
                                        path: path.clone(),
                                        diagnostic,
                                    })?;
                                edits.metadata.push(MetadataEdit {
                                    id,
                                    path: path.clone(),
                                    before: previous.revision().clone(),
                                    after: record.revision().clone(),
                                    source: after[record.span()].to_owned(),
                                    discovered: record
                                        .metadata()
                                        .annotation(crate::DISCOVERED)
                                        .is_some(),
                                });
                                continue;
                            }
                            edits.removed.push((
                                id.clone(),
                                path.clone(),
                                previous.revision().clone(),
                            ));
                        }
                        edits.added.entry(path.clone()).or_default().insert(id);
                        added += 1;
                    }
                }
                edits.removed.extend(
                    records
                        .into_iter()
                        .map(|(id, record)| (id, path.clone(), record.revision().clone())),
                );
                if added + edits.removed.len() + edits.metadata.len() > 16_384 {
                    return Ok(None);
                }
            }
        }
        Ok(Some(edits))
    }

    pub(crate) fn compact_shard(
        &self,
        manifest: &Manifest,
        path: &str,
        blob: &Blob,
    ) -> Result<(String, Vec<(Digest, Record)>)> {
        let bytes = self.read_one(blob, MAX_SHARD)?;
        let (text, document) = parse_shard(path, &bytes)?;
        let entries = ordered_shard_records(manifest, path, document)?;
        Ok((text.to_owned(), entries))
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
}
