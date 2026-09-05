use std::{
    collections::{BTreeMap, BTreeSet},
    ops::{Bound, Range},
    sync::Arc,
    time::SystemTime,
};

use trakkin_mappings_language::{
    Digest, EvaluationBudget, Expression, Meaning, NativeRef, Polarity, Record, contradicts,
    evaluate, parse_record, parse_with_limits,
};

use crate::{
    Commit, Error, GitRepository, GitTransport, Manifest, RemoteBranch, Result,
    layout::{MAX_SHARD, PathKind, SHARD_LIMITS},
    location::{Location, short_branch},
};

#[derive(Debug)]
pub struct Assertion {
    pub path: String,
    pub text: String,
    pub record: Record,
}

// Parsed records are many times larger than their text, so they are parsed again when read.
#[derive(Clone)]
pub struct Snapshot {
    commit: Commit,
    manifest: Manifest,
    entries: BTreeMap<Digest, Entry>,
    pub(crate) shards: BTreeMap<String, Arc<Shard>>,
    references: Postings,
    rejections: Postings,
}

type Postings = BTreeMap<NativeRef, BTreeSet<Digest>>;

pub(crate) struct Shard {
    path: String,
    pub(crate) text: String,
}

#[derive(Clone)]
struct Entry {
    shard: Arc<Shard>,
    span: Range<u32>,
}

pub struct Candidate<'a> {
    corpus: &'a Corpus,
    base: Commit,
    commit: Option<Commit>,
}

pub struct Corpus {
    git: GitRepository,
    branch: String,
    remote: Option<RemoteBranch>,
    expected_instance: String,
    visible: Option<Arc<Snapshot>>,
    observed: Option<(Commit, SystemTime)>,
}

impl Assertion {
    pub fn evaluated(&self) -> Meaning {
        evaluate(&self.record, &mut EvaluationBudget::default())
            .expect("indexed assertions were evaluated when loaded")
    }
}

impl Shard {
    pub(crate) fn records(&self) -> impl Iterator<Item = Record> {
        parse_with_limits(&self.text, SHARD_LIMITS)
            .expect("indexed shards were parsed when loaded")
            .into_records()
            .into_iter()
    }
}

impl Entry {
    fn text(&self) -> &str {
        &self.shard.text[self.span.start as usize..self.span.end as usize]
    }

    fn assertion(&self) -> Assertion {
        Assertion {
            path: self.shard.path.clone(),
            text: self.text().to_owned(),
            record: parse_record(self.text(), SHARD_LIMITS)
                .expect("indexed assertions were parsed when loaded"),
        }
    }
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.shard.path == other.shard.path && self.text() == other.text()
    }
}

impl Snapshot {
    pub fn commit(&self) -> &Commit {
        &self.commit
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn contains(&self, id: &Digest) -> bool {
        self.entries.contains_key(id)
    }

    pub fn get(&self, id: &Digest) -> Option<Assertion> {
        self.entries.get(id).map(Entry::assertion)
    }

    pub fn assertions(
        &self,
        after: Option<&Digest>,
        limit: usize,
    ) -> impl Iterator<Item = (&Digest, Assertion)> {
        self.entries
            .range::<Digest, _>((
                after.map_or(Bound::Unbounded, Bound::Excluded),
                Bound::Unbounded,
            ))
            .take(limit)
            .map(|(id, entry)| (id, entry.assertion()))
    }

    pub fn by_reference(
        &self,
        reference: &NativeRef,
        after: Option<&Digest>,
        limit: usize,
    ) -> impl Iterator<Item = (&Digest, Assertion)> {
        self.references
            .get(reference)
            .into_iter()
            .flat_map(move |ids| {
                ids.range::<Digest, _>((
                    after.map_or(Bound::Unbounded, Bound::Excluded),
                    Bound::Unbounded,
                ))
            })
            .take(limit)
            .map(|id| (id, self.entries[id].assertion()))
    }

    pub fn changed_since<'a>(&'a self, base: &'a Self) -> impl Iterator<Item = &'a Digest> {
        base.entries
            .keys()
            .chain(self.entries.keys())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|id| base.entries.get(id) != self.entries.get(id))
    }

    fn empty(commit: Commit, manifest: Manifest) -> Self {
        Self {
            commit,
            manifest,
            entries: BTreeMap::new(),
            shards: BTreeMap::new(),
            references: Postings::new(),
            rejections: Postings::new(),
        }
    }

    pub(crate) fn insert_shard(&mut self, path: &str, bytes: &[u8]) -> Result<()> {
        let (directory, leaf) = path.rsplit_once('/').expect("validated shard path");
        let leaf = leaf
            .strip_suffix(".trk")
            .expect("validated shard extension");
        if (1..leaf.len()).any(|length| {
            self.shards
                .contains_key(&format!("{directory}/{}.trk", &leaf[..length]))
        }) || self
            .shards
            .range(format!("{directory}/{leaf}0")..)
            .next()
            .is_some_and(|(path, _)| path.starts_with(&format!("{directory}/{leaf}")))
        {
            return Err(Error::Invalid(format!(
                "overlapping radix leaves at {path}"
            )));
        }
        let input = std::str::from_utf8(bytes)
            .map_err(|_| Error::Invalid(format!("non-UTF-8 shard: {path}")))?;
        let document =
            parse_with_limits(input, SHARD_LIMITS).map_err(|diagnostic| Error::Language {
                path: path.into(),
                diagnostic,
            })?;
        let shard = Arc::new(Shard {
            path: path.to_owned(),
            text: input.to_owned(),
        });
        let mut last = None;
        for record in document.into_records() {
            let id = record.assertion_id();
            self.manifest.layout().check_placement(path, &record, &id)?;
            if last.as_ref() == Some(&id) {
                return Err(Error::Invalid(format!(
                    "duplicate assertion {id} in {path}"
                )));
            }
            if last.as_ref() > Some(&id) {
                return Err(Error::Invalid(format!(
                    "records are not in assertion ID order: {path}"
                )));
            }
            let meaning = evaluate_record(&self.manifest, path, &record)?;
            self.insert(&shard, id.clone(), &record, &meaning)?;
            last = Some(id);
        }
        self.shards.insert(path.to_owned(), shard);
        Ok(())
    }

    fn insert(
        &mut self,
        shard: &Arc<Shard>,
        id: Digest,
        record: &Record,
        meaning: &Meaning,
    ) -> Result<()> {
        if let Some(existing) = self.entries.get(&id) {
            let detail = if existing.assertion().record.canonical_statement()
                == record.canonical_statement()
            {
                "duplicate assertion"
            } else {
                "assertion digest collision"
            };
            return Err(Error::Invalid(format!(
                "{detail} {id}: {} and {}",
                existing.shard.path, shard.path
            )));
        }
        let statement = record.statement();
        let polarity = statement.operator.polarity;
        let candidates = match polarity {
            Polarity::Assert => &self.rejections,
            Polarity::Reject => &self.references,
        };
        let posted = |expression: &Expression| {
            expression
                .selections
                .iter()
                .filter_map(|selection| candidates.get(&selection.root))
                .flatten()
                .collect::<BTreeSet<_>>()
        };
        for other in posted(&statement.left).intersection(&posted(&statement.right)) {
            if contradicts(meaning, &self.entries[*other].assertion().evaluated()) {
                return Err(Error::Invalid(format!(
                    "proved contradiction between {id} and {other}"
                )));
            }
        }
        for reference in roots(record) {
            if polarity == Polarity::Reject {
                self.rejections
                    .entry(reference.clone())
                    .or_default()
                    .insert(id.clone());
            }
            self.references
                .entry(reference.clone())
                .or_default()
                .insert(id.clone());
        }
        let span = record.span();
        let entry = Entry {
            shard: Arc::clone(shard),
            span: span.start as u32..span.end as u32,
        };
        self.entries.insert(id, entry);
        Ok(())
    }

    pub(crate) fn remove_shard(&mut self, path: &str) {
        for record in self
            .shards
            .remove(path)
            .iter()
            .flat_map(|shard| shard.records())
        {
            let id = record.assertion_id();
            for reference in roots(&record) {
                for postings in [&mut self.references, &mut self.rejections] {
                    if let Some(ids) = postings.get_mut(reference) {
                        ids.remove(&id);
                    }
                }
            }
            self.entries.remove(&id);
        }
    }
}

pub(crate) fn evaluate_record(manifest: &Manifest, path: &str, record: &Record) -> Result<Meaning> {
    let error = |diagnostic| Error::Language {
        path: path.into(),
        diagnostic,
    };
    record
        .check_selections(|selection| manifest.check_selection(selection))
        .map_err(error)?;
    evaluate(record, &mut EvaluationBudget::default()).map_err(error)
}

pub(crate) fn roots(record: &Record) -> impl Iterator<Item = &NativeRef> {
    record
        .statement()
        .selections()
        .map(|selection| &selection.root)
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

impl Corpus {
    pub fn tree_id(&self, commit: &Commit) -> Result<String> {
        self.git.tree_id(commit)
    }

    pub fn verify_head(&self, expected: &Commit) -> Result<String> {
        if self.git.head(&self.branch)? != *expected {
            return Err(Error::Conflict(
                "repository head changed during discovery".into(),
            ));
        }
        self.tree_id(expected)
    }

    pub fn local_inferred(git: GitRepository, branch: &str) -> Result<Self> {
        let commit = git.head(branch)?;
        let manifest = read_manifest(&git, &commit)?;
        Self::local(git, branch, &manifest.instance)
    }

    pub fn instance(&self) -> &str {
        &self.expected_instance
    }

    pub fn location(&self) -> Location {
        match &self.remote {
            Some(remote) => Location::recorded(
                remote.url().to_owned(),
                short_branch(remote.branch_ref()).to_owned(),
            ),
            None => Location::local(self.git.path(), &self.branch),
        }
    }

    pub fn local(git: GitRepository, branch: &str, expected_instance: &str) -> Result<Self> {
        crate::git::check_branch(branch)?;
        Ok(Self {
            git,
            branch: branch.into(),
            remote: None,
            expected_instance: expected_instance.into(),
            visible: None,
            observed: None,
        })
    }

    pub fn remote(
        git: GitRepository,
        url: &str,
        branch: &str,
        expected_instance: &str,
    ) -> Result<Self> {
        let remote = RemoteBranch::new(url, branch, GitTransport::HttpsOnly)?;
        Self::tracking(git, remote, Some(expected_instance))
    }

    pub(crate) fn tracking(
        git: GitRepository,
        remote: RemoteBranch,
        expected_instance: Option<&str>,
    ) -> Result<Self> {
        let instance = match expected_instance {
            Some(instance) => instance.to_owned(),
            None => read_manifest(&git, &git.fetch_branch(&remote)?)?.instance,
        };
        let mut corpus = Self::local(git, remote.branch_ref(), &instance)?;
        corpus.remote = Some(remote);
        Ok(corpus)
    }

    pub fn commit_local(
        &self,
        base: &Snapshot,
        patch: &crate::Patch,
        limits: crate::PatchLimits,
        message: &str,
    ) -> Result<Option<Commit>> {
        self.prepare_local(base, patch, limits, message)?.publish()
    }

    pub fn prepare_local(
        &self,
        base: &Snapshot,
        patch: &crate::Patch,
        limits: crate::PatchLimits,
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

    pub fn visible(&self) -> Option<Arc<Snapshot>> {
        self.visible.clone()
    }

    pub fn observed(&self) -> Option<&(Commit, SystemTime)> {
        self.observed.as_ref()
    }

    pub fn refresh(&mut self) -> Result<Arc<Snapshot>> {
        let commit = self.observe_head()?;
        self.check_forward(&commit)?;
        if let Some(base) = &self.visible
            && base.commit() == &commit
        {
            return Ok(Arc::clone(base));
        }
        let staged = Arc::new(self.load(&commit)?);
        self.visible = Some(Arc::clone(&staged));
        Ok(staged)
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

    pub fn candidate(&self, commit: &Commit) -> Result<Snapshot> {
        if let Some(base) = &self.visible
            && !self.git.is_ancestor(base.commit(), commit)?
        {
            return Err(Error::Rebuild(
                "candidate does not include the accepted base",
            ));
        }
        self.load(commit)
    }

    pub fn patch_inputs(
        &self,
        revision: &Commit,
        paths: &[String],
    ) -> Result<BTreeMap<String, Vec<u8>>> {
        if paths.len() > 128 {
            return Err(Error::Limit("patch preview paths"));
        }
        let blobs = self.git.tree(revision, paths)?;
        let mut remaining = 16 * 1024 * 1024;
        blobs
            .into_iter()
            .filter(|(path, _)| paths.contains(path))
            .map(|(path, blob)| {
                if blob.size > remaining {
                    return Err(Error::Limit("Git blob size"));
                }
                remaining -= blob.size;
                let content = self.git.read(&[&blob])?.pop().expect("one requested blob");
                Ok((path, content))
            })
            .collect()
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

    fn load(&self, commit: &Commit) -> Result<Snapshot> {
        let mut staged = Snapshot::empty(commit.clone(), self.read_manifest(commit)?);
        let mut shards = Vec::new();
        for (path, blob) in self.git.tree(commit, &[])? {
            if staged.manifest.layout().classify(&path)? != PathKind::Shard {
                continue;
            }
            if blob.size > MAX_SHARD {
                return Err(Error::Limit("Git shard bytes"));
            }
            shards.push((path, blob));
        }
        let blobs: Vec<_> = shards.iter().map(|(_, blob)| blob).collect();
        for ((path, _), bytes) in shards.iter().zip(self.git.read(&blobs)?) {
            staged.insert_shard(path, &bytes)?;
        }
        Ok(staged)
    }
}

fn read_manifest(git: &GitRepository, commit: &Commit) -> Result<Manifest> {
    let (_, blob) = git
        .tree(commit, &["manifest.toml".to_owned()])?
        .into_iter()
        .find(|(name, _)| name == "manifest.toml")
        .ok_or_else(|| Error::Invalid("missing manifest".into()))?;
    if blob.size > 64 * 1024 {
        return Err(Error::Limit("Git blob size"));
    }
    Manifest::parse(&git.read(&[&blob])?.pop().expect("one requested blob"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn postings_agree_with_exhaustive_contradiction_checks() {
        let manifest = Manifest::parse(
            b"version=1\ninstance='test'\nlicenses=['CC0-1.0']\n[namespaces]\na={}\nb={}\n",
        )
        .unwrap();
        let positive = [
            "a://1 => b://1\n",
            "a://1 <=> b://1\n",
            "b://1 => a://1\n",
            "{a://1, a://2} <=> {b://1}\n",
            "a://1 @2 <=> [b://1, b://2]\n",
            "a://2 => b://1\n",
        ];
        let negative = [
            "a://1 !=> b://1\n",
            "b://1 !<=> a://1\n",
            "a://1 !=> b://2\n",
            "{b://1} !<=> {a://1, a://2}\n",
            "[b://1, b://2] !<=> a://1 @2\n",
            "b://1 !=> a://2\n",
        ];
        for first in positive {
            for second in negative {
                let second = format!("# Reason for denial\n{second}");
                for (left, right) in [(first, second.as_str()), (second.as_str(), first)] {
                    let mut snapshot =
                        Snapshot::empty("1".repeat(40).parse().unwrap(), manifest.clone());
                    let read = |text: &str| {
                        let record = parse_record(text, SHARD_LIMITS).unwrap();
                        let meaning = evaluate(&record, &mut EvaluationBudget::default()).unwrap();
                        (record, meaning)
                    };
                    let mut insert = |text: &str| {
                        let (record, meaning) = read(text);
                        let shard = Arc::new(Shard {
                            path: "fixture".into(),
                            text: text.into(),
                        });
                        snapshot.insert(&shard, record.assertion_id(), &record, &meaning)
                    };
                    let expected = contradicts(&read(left).1, &read(right).1);
                    insert(left).unwrap();
                    assert_eq!(insert(right).is_err(), expected);
                }
            }
        }
    }
}
