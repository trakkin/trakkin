use std::collections::{BTreeMap, BTreeSet, VecDeque};

use trakkin_mappings_language::{Digest, Record};

use super::{evaluate_record, manifest_bytes, ordered_shard_records, parallel, parse_shard};
use crate::{
    Commit, Error, GitRepository, Manifest, Result,
    git::Blob,
    layout::{Layout, MAX_ANCILLARY, MAX_SHARD, PathKind},
};

const BATCH_SHARDS: usize = 256;
const BATCH_BYTES: usize = 8 * 1024 * 1024;

pub struct Changes {
    git: GitRepository,
    manifest: Manifest,
    base: Option<Commit>,
    target: Commit,
    pending: VecDeque<PendingShard>,
}

pub struct ShardChange {
    pub path: String,
    pub records: Vec<(Digest, Record)>,
}

struct PendingShard {
    path: String,
    after: Option<Blob>,
}

impl Changes {
    pub fn between(git: GitRepository, base: Option<&Commit>, target: &Commit) -> Result<Self> {
        let manifest = Manifest::parse_lenient(&manifest_bytes(&git, target)?)?;
        let incremental = match base {
            Some(base) if git.contains(base)? && git.is_ancestor(base, target)? => {
                let paths = git.changes(base, target)?;
                (!paths.iter().any(|path| path == "manifest.toml")).then_some((base, paths))
            }
            _ => None,
        };
        let (base, pending) = match incremental {
            Some((base, paths)) => (
                Some(base.clone()),
                changed_shards(&git, &manifest, target, &paths)?,
            ),
            None => (None, all_shards(&git, &manifest, target)?),
        };
        Ok(Self {
            git,
            manifest,
            base,
            target: target.clone(),
            pending,
        })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn base(&self) -> Option<&Commit> {
        self.base.as_ref()
    }

    pub fn target(&self) -> &Commit {
        &self.target
    }

    pub fn next_batch(&mut self) -> Result<Option<Vec<ShardChange>>> {
        let mut batch = Vec::new();
        let mut bytes = 0;
        while let Some(shard) = self.pending.front() {
            let size = shard.after.as_ref().map_or(0, |blob| blob.size);
            if !batch.is_empty() && (batch.len() == BATCH_SHARDS || bytes + size > BATCH_BYTES) {
                break;
            }
            bytes += size;
            batch.extend(self.pending.pop_front());
        }
        if batch.is_empty() {
            return Ok(None);
        }
        let blobs = batch
            .iter()
            .filter_map(|shard| shard.after.as_ref())
            .collect::<Vec<_>>();
        let mut contents = self.git.read(&blobs)?.into_iter();
        let shards = batch
            .into_iter()
            .map(|shard| {
                let bytes = shard.after.and_then(|_| contents.next());
                (shard.path, bytes)
            })
            .collect::<Vec<_>>();
        parallel(&shards, |(path, bytes)| {
            let mut records = Vec::new();
            if let Some(bytes) = bytes {
                let (_, document) = parse_shard(path, bytes)?;
                for (digest, record) in ordered_shard_records(&self.manifest, path, document)? {
                    evaluate_record(&self.manifest, path, &record)?;
                    records.push((digest, record));
                }
            }
            Ok(ShardChange {
                path: path.clone(),
                records,
            })
        })
        .into_iter()
        .collect::<Result<_>>()
        .map(Some)
    }
}

fn all_shards(
    git: &GitRepository,
    manifest: &Manifest,
    target: &Commit,
) -> Result<VecDeque<PendingShard>> {
    let mut tree = git.tree(target, &[])?;
    tree.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    if let Some(pair) = tree.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(Error::Invalid(format!("duplicate Git path {}", pair[0].0)));
    }
    let layout = manifest.layout();
    layout.check_leaves(tree.iter().map(|(path, _)| path.as_str()))?;
    let mut pending = VecDeque::new();
    for (path, blob) in tree {
        if check_entry(layout, &path, Some(&blob))? {
            pending.push_back(PendingShard {
                path,
                after: Some(blob),
            });
        }
    }
    Ok(pending)
}

fn changed_shards(
    git: &GitRepository,
    manifest: &Manifest,
    target: &Commit,
    paths: &[String],
) -> Result<VecDeque<PendingShard>> {
    let layout = manifest.layout();
    let mut pending = VecDeque::new();
    let mut directories = BTreeSet::new();
    for paths in paths.chunks(64) {
        let mut after = blobs(git, target, paths)?;
        for path in paths {
            let after = after.remove(path);
            if !check_entry(layout, path, after.as_ref())? {
                continue;
            }
            if let Some((directory, _)) = path.rsplit_once('/') {
                directories.insert(directory.to_owned());
            }
            pending.push_back(PendingShard {
                path: path.clone(),
                after,
            });
        }
    }
    for directories in directories.into_iter().collect::<Vec<_>>().chunks(32) {
        let siblings = git.tree(target, directories)?;
        layout.check_leaves(siblings.iter().map(|(path, _)| path.as_str()))?;
    }
    Ok(pending)
}

fn blobs(git: &GitRepository, commit: &Commit, paths: &[String]) -> Result<BTreeMap<String, Blob>> {
    Ok(git
        .tree(commit, paths)?
        .into_iter()
        .filter(|(path, _)| paths.contains(path))
        .collect())
}

fn check_entry(layout: Layout<'_>, path: &str, blob: Option<&Blob>) -> Result<bool> {
    let size = blob.map_or(0, |blob| blob.size);
    match layout.classify(path)? {
        PathKind::Shard if size > MAX_SHARD => Err(Error::Limit("Git shard bytes")),
        PathKind::Shard => Ok(true),
        PathKind::Other if size > MAX_ANCILLARY => Err(Error::Limit("ancillary blob size")),
        PathKind::Manifest | PathKind::Other => Ok(false),
    }
}
