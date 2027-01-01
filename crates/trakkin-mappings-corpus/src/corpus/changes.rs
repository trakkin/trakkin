use trakkin_mappings_language::{Digest, Record};

use super::{
    read_manifest_bytes,
    shards::{ShardBlobs, all_shards, changed_shards, parallel, read_batch, shard_records},
    snapshot::evaluate_record,
};
use crate::{Commit, GitRepository, Manifest, Result, layout::MANIFEST_PATH};

pub struct Changes {
    git: GitRepository,
    manifest: Manifest,
    base: Option<Commit>,
    target: Commit,
    pending: ShardBlobs,
}

pub struct ShardChange {
    pub path: String,
    pub records: Vec<(Digest, Record)>,
}

impl Changes {
    pub fn between(git: GitRepository, base: Option<&Commit>, target: &Commit) -> Result<Self> {
        let manifest = Manifest::parse_lenient(&read_manifest_bytes(&git, target)?)?;
        let incremental = match base {
            Some(base) if git.contains(base)? && git.is_ancestor(base, target)? => {
                let paths = git.changes(base, target)?;
                (!paths.iter().any(|path| path == MANIFEST_PATH)).then_some((base, paths))
            }
            _ => None,
        };
        let (base, pending) = match incremental {
            Some((base, paths)) => (
                Some(base.clone()),
                changed_shards(&git, manifest.layout(), target, &paths)?,
            ),
            None => (None, all_shards(&git, manifest.layout(), target)?),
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
        let shards = read_batch(&self.git, &mut self.pending)?;
        if shards.is_empty() {
            return Ok(None);
        }
        parallel(&shards, |(path, bytes)| {
            self.shard_change(path, bytes.as_deref())
        })
        .into_iter()
        .collect::<Result<_>>()
        .map(Some)
    }

    fn shard_change(&self, path: &str, bytes: Option<&[u8]>) -> Result<ShardChange> {
        let records = match bytes {
            Some(bytes) => shard_records(&self.manifest, path, bytes)?.1,
            None => Vec::new(),
        };
        for (_, record) in &records {
            evaluate_record(&self.manifest, path, record)?;
        }
        Ok(ShardChange {
            path: path.into(),
            records,
        })
    }
}
