mod changes;
mod compact;
mod shards;
mod snapshot;

pub use changes::{Changes, ShardChange};
pub use compact::{CompactEdits, CompactRevision, MetadataEdit};
pub(crate) use snapshot::evaluate_record;
pub use snapshot::{Assertion, Evaluated, Snapshot, indexed_references};

use std::{collections::BTreeMap, sync::Arc, time::SystemTime};

use trakkin_mappings_language::Digest;

use crate::{
    Commit, Error, GitRepository, Manifest, Patch, PatchLimits, RemoteBranch, Result,
    git::{Blob, check_branch, short_branch},
    layout::{MANIFEST_PATH, MAX_SHARD_BYTES, PathKind},
    location::Location,
};
use shards::{all_shards, blobs_at, changed_shards, parse_shard, read_batch};
use snapshot::evaluate_assertion;

const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_PATCH_INPUT_BYTES: usize = 16 * 1024 * 1024;
const MAX_PATCH_INPUTS: usize = 128;

pub struct Corpus {
    git: GitRepository,
    branch: String,
    remote: Option<RemoteBranch>,
    expected_instance: String,
    visible: Option<Arc<Snapshot>>,
    observed: Option<(Commit, SystemTime)>,
}

pub struct Candidate<'a> {
    corpus: &'a Corpus,
    base: Commit,
    commit: Option<Commit>,
}

impl Corpus {
    pub fn local(git: GitRepository, branch: &str, expected_instance: &str) -> Result<Self> {
        check_branch(branch)?;
        Ok(Self {
            git,
            branch: branch.into(),
            remote: None,
            expected_instance: expected_instance.into(),
            visible: None,
            observed: None,
        })
    }

    pub fn local_inferred(git: GitRepository, branch: &str) -> Result<Self> {
        let commit = git.head(branch)?;
        let manifest = read_manifest(&git, &commit)?;
        Self::local(git, branch, &manifest.instance)
    }

    pub(crate) fn tracking(
        git: GitRepository,
        remote: RemoteBranch,
        expected_instance: Option<&str>,
    ) -> Result<Self> {
        let instance = match expected_instance {
            Some(instance) => instance.into(),
            None => read_manifest(&git, &git.fetch_branch(&remote)?)?.instance,
        };
        let mut corpus = Self::local(git, remote.branch_ref(), &instance)?;
        corpus.remote = Some(remote);
        Ok(corpus)
    }

    pub fn instance(&self) -> &str {
        &self.expected_instance
    }

    pub fn location(&self) -> Location {
        match &self.remote {
            Some(remote) => Location::recorded(
                remote.url().into(),
                short_branch(remote.branch_ref()).into(),
            ),
            None => Location::local(self.git.path(), &self.branch),
        }
    }

    pub fn visible(&self) -> Option<Arc<Snapshot>> {
        self.visible.clone()
    }

    pub fn observed(&self) -> Option<&(Commit, SystemTime)> {
        self.observed.as_ref()
    }

    pub fn observe_revision(&mut self) -> Result<Commit> {
        let tip = self.observe_head()?;
        self.read_manifest(&tip)?;
        Ok(tip)
    }

    pub fn refresh(&mut self) -> Result<Arc<Snapshot>> {
        let commit = self.observe_head()?;
        self.check_forward(&commit)?;
        if let Some(base) = &self.visible
            && base.commit() == &commit
        {
            return Ok(Arc::clone(base));
        }
        let staged = Arc::new(self.load(&commit, self.visible.as_deref())?);
        self.visible = Some(Arc::clone(&staged));
        Ok(staged)
    }

    pub fn resume(&mut self, indexed: &Commit) -> Result<Arc<Snapshot>> {
        let tip = self.observe_head()?;
        self.check_forward(&tip)?;
        if indexed != &tip && !self.git.is_ancestor(indexed, &tip)? {
            return Err(Error::Rebuild(
                "indexed revision is outside the configured ref history",
            ));
        }
        let base = match &self.visible {
            Some(visible) if visible.commit() == indexed => Arc::clone(visible),
            visible => Arc::new(self.load(indexed, visible.as_deref())?),
        };
        let next = if tip == *indexed {
            Arc::clone(&base)
        } else {
            Arc::new(self.load(&tip, Some(&base))?)
        };
        self.visible = Some(next);
        Ok(base)
    }

    pub fn candidate(&self, commit: &Commit) -> Result<Snapshot> {
        if let Some(base) = &self.visible
            && !self.git.is_ancestor(base.commit(), commit)?
        {
            return Err(Error::Rebuild(
                "candidate does not include the accepted base",
            ));
        }
        self.load(commit, self.visible.as_deref())
    }

    pub fn historical(
        &self,
        commit: &Commit,
        path: &str,
        id: &Digest,
    ) -> Result<Option<Assertion>> {
        let head = self
            .visible
            .as_ref()
            .ok_or(Error::Rebuild("no visible revision"))?;
        if !self.git.is_ancestor(commit, head.commit())? {
            return Err(Error::Invalid(
                "historical revision is outside the accepted lineage".into(),
            ));
        }
        let manifest = self.read_manifest(commit)?;
        if manifest.layout().classify(path)? != PathKind::Shard {
            return Err(Error::Invalid("historical path is not a shard".into()));
        }
        let Some(blob) = blobs_at(&self.git, commit, &[path.into()])?.remove(path) else {
            return Ok(None);
        };
        let bytes = read_blob(&self.git, &blob, MAX_SHARD_BYTES)?;
        let (text, document) = parse_shard(path, &bytes)?;
        let Some(record) = document
            .into_records()
            .into_iter()
            .find(|record| record.assertion_id() == *id)
        else {
            return Ok(None);
        };
        manifest.layout().check_placement(path, &record, id)?;
        evaluate_assertion(&manifest, path, text, record).map(|evaluated| Some(evaluated.assertion))
    }

    pub fn verify_head(&self, expected: &Commit) -> Result<String> {
        if self.git.head(&self.branch)? != *expected {
            return Err(Error::Conflict(
                "repository head changed during discovery".into(),
            ));
        }
        self.tree_id(expected)
    }

    pub fn tree_id(&self, commit: &Commit) -> Result<String> {
        self.git.tree_id(commit)
    }

    pub fn retain_rebuild(&self, target: &Commit, retain: bool) -> Result<()> {
        self.git.retain_rebuild(target, retain)
    }

    pub fn patch_inputs(
        &self,
        revision: &Commit,
        paths: &[String],
    ) -> Result<BTreeMap<String, Vec<u8>>> {
        if paths.len() > MAX_PATCH_INPUTS {
            return Err(Error::Limit("patch preview paths"));
        }
        let mut remaining = MAX_PATCH_INPUT_BYTES;
        blobs_at(&self.git, revision, paths)?
            .into_iter()
            .map(|(path, blob)| {
                let content = read_blob(&self.git, &blob, remaining)?;
                remaining -= content.len();
                Ok((path, content))
            })
            .collect()
    }

    pub fn commit_local(
        &self,
        base: &Snapshot,
        patch: &Patch,
        limits: PatchLimits,
        message: &str,
    ) -> Result<Option<Commit>> {
        self.prepare_local(base, patch, limits, message)?.publish()
    }

    pub fn prepare_local(
        &self,
        base: &Snapshot,
        patch: &Patch,
        limits: PatchLimits,
        message: &str,
    ) -> Result<Candidate<'_>> {
        if self.remote.is_some() || base.manifest().instance != self.expected_instance {
            return Err(Error::Invalid(
                "bulk writes require the matching local repository".into(),
            ));
        }
        let (files, _) = patch.apply(base, limits)?;
        let layout = base.manifest().layout();
        for file in &files {
            if layout.classify(&file.path)? != PathKind::Shard {
                return Err(Error::Invalid(
                    "bulk edits must change assertions only".into(),
                ));
            }
        }
        let commit = self
            .git
            .prepare_local(&self.branch, base.commit(), &files, message)?;
        Ok(Candidate {
            corpus: self,
            base: base.commit().clone(),
            commit,
        })
    }

    fn check_forward(&self, tip: &Commit) -> Result<()> {
        if let Some(base) = &self.visible
            && base.commit() != tip
            && !self.git.is_ancestor(base.commit(), tip)?
        {
            return Err(Error::Rebuild(
                "observed revision is not a descendant of the visible revision",
            ));
        }
        Ok(())
    }

    fn observe_head(&mut self) -> Result<Commit> {
        let head = match &self.remote {
            Some(remote) => self.git.fetch_branch(remote)?,
            None => self.git.head(&self.branch)?,
        };
        self.observed = Some((head.clone(), SystemTime::now()));
        Ok(head)
    }

    fn load(&self, commit: &Commit, base: Option<&Snapshot>) -> Result<Snapshot> {
        let changed = base
            .map(|base| self.git.changes(base.commit(), commit))
            .transpose()?;
        let manifest = match (base, &changed) {
            (Some(base), Some(paths)) if !paths.iter().any(|path| path == MANIFEST_PATH) => {
                base.manifest().clone()
            }
            _ => self.read_manifest(commit)?,
        };
        let (mut staged, mut pending) = match (base, &changed) {
            (Some(base), Some(paths)) if base.manifest() == &manifest => (
                base.next(commit.clone()),
                changed_shards(&self.git, manifest.layout(), commit, paths)?,
            ),
            _ => {
                let pending = all_shards(&self.git, manifest.layout(), commit)?;
                (Snapshot::empty(commit.clone(), manifest), pending)
            }
        };
        for path in pending.keys() {
            staged.remove_shard(path);
        }
        while !pending.is_empty() {
            let batch = read_batch(&self.git, &mut pending)?;
            let shards: Vec<_> = batch
                .iter()
                .filter_map(|(path, bytes)| Some((path.as_str(), bytes.as_deref()?)))
                .collect();
            staged.insert_shards(&shards)?;
        }
        if let Some(base) = base {
            for id in staged.changed_since(base) {
                if let (Some(old), Some(new)) = (base.get(id), staged.get(id))
                    && old.record.canonical_statement() != new.record.canonical_statement()
                {
                    return Err(Error::Invalid(format!(
                        "assertion digest collision across revisions: {id}"
                    )));
                }
            }
        }
        Ok(staged)
    }

    fn read_manifest(&self, commit: &Commit) -> Result<Manifest> {
        let manifest = read_manifest(&self.git, commit)?;
        if manifest.instance != self.expected_instance {
            return Err(Error::Invalid(
                "manifest instance does not match consumer configuration".into(),
            ));
        }
        Ok(manifest)
    }
}

impl Candidate<'_> {
    pub fn commit(&self) -> Option<&Commit> {
        self.commit.as_ref()
    }

    pub fn publish(self) -> Result<Option<Commit>> {
        if let Some(commit) = &self.commit {
            self.corpus
                .git
                .advance(&self.corpus.branch, &self.base, commit)?;
        }
        if self.corpus.git.head(&self.corpus.branch)? != *self.commit.as_ref().unwrap_or(&self.base)
        {
            return Err(Error::Conflict(
                "candidate revision changed during publication".into(),
            ));
        }
        Ok(self.commit)
    }
}

fn read_manifest(git: &GitRepository, commit: &Commit) -> Result<Manifest> {
    Manifest::parse(&read_manifest_bytes(git, commit)?)
}

fn read_manifest_bytes(git: &GitRepository, commit: &Commit) -> Result<Vec<u8>> {
    let blob = blobs_at(git, commit, &[MANIFEST_PATH.into()])?
        .remove(MANIFEST_PATH)
        .ok_or_else(|| Error::Invalid("missing manifest".into()))?;
    read_blob(git, &blob, MAX_MANIFEST_BYTES)
}

fn read_blob(git: &GitRepository, blob: &Blob, limit: usize) -> Result<Vec<u8>> {
    if blob.size > limit {
        return Err(Error::Limit("Git blob size"));
    }
    Ok(git.read(&[blob])?.pop().expect("one requested blob"))
}

#[cfg(test)]
pub(crate) mod tests;
