mod changes;
pub(crate) mod compact;

pub use changes::{Changes, ShardChange};
pub use compact::{CompactEdits, CompactRevision, MetadataEdit};

use std::{
    cell::LazyCell,
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
    ops::{Bound, Range},
    sync::{Arc, LazyLock},
    time::SystemTime,
};

use imbl::{OrdMap, OrdSet, ordmap::DiffItem};
use trakkin_mappings_language::{
    Digest, Document, EvaluationBudget, Expression, Meaning, NativeRef, Polarity, Record,
    contradicts, evaluate, parse_record, parse_with_limits,
};

use crate::{
    Commit, Error, GitRepository, GitTransport, Manifest, RemoteBranch, Result,
    git::Blob,
    layout::{MAX_ANCILLARY, MAX_SHARD, PathKind, SHARD_LIMITS},
    location::{Location, short_branch},
};

static LOWEST_DIGEST: LazyLock<Digest> = LazyLock::new(|| {
    format!("sha256:{}", "0".repeat(64))
        .parse()
        .expect("valid digest")
});

#[derive(Debug)]
pub struct Assertion {
    pub path: String,
    pub text: String,
    pub record: Record,
}

#[derive(Debug)]
pub struct Evaluated {
    pub assertion: Assertion,
    pub meaning: Meaning,
    pub fingerprint: Digest,
}

// Parsed records are many times larger than their text, so they are parsed again when read.
#[derive(Clone)]
pub struct Snapshot {
    commit: Commit,
    manifest: Manifest,
    entries: OrdMap<Digest, Entry>,
    pub(crate) shards: OrdMap<String, Arc<Shard>>,
    references: Postings,
    rejections: Postings,
}

type Postings = OrdSet<(u64, Digest)>;

pub(crate) struct Shard {
    path: String,
    pub(crate) text: String,
}

#[derive(Clone)]
struct Entry {
    shard: Arc<Shard>,
    span: Range<u32>,
}

struct Row {
    id: Digest,
    span: Range<u32>,
    polarity: Polarity,
    left: BTreeSet<u64>,
    right: BTreeSet<u64>,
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

impl Row {
    fn new(id: Digest, record: &Record) -> Self {
        let statement = record.statement();
        let keys = |expression: &Expression| {
            expression
                .selections
                .iter()
                .map(|selection| reference_key(&selection.root))
                .collect()
        };
        let span = record.span();
        Self {
            id,
            span: span.start as u32..span.end as u32,
            polarity: statement.operator.polarity,
            left: keys(&statement.left),
            right: keys(&statement.right),
        }
    }

    fn references(&self) -> impl Iterator<Item = (u64, Digest)> {
        self.left
            .union(&self.right)
            .map(|key| (*key, self.id.clone()))
    }
}

fn reference_key(reference: &NativeRef) -> u64 {
    let mut hasher = DefaultHasher::new();
    reference.hash(&mut hasher);
    hasher.finish()
}

fn posted<'a>(
    postings: &'a Postings,
    key: u64,
    after: Option<&Digest>,
) -> impl Iterator<Item = &'a Digest> {
    let lower = match after {
        Some(after) => Bound::Excluded((key, after.clone())),
        None => Bound::Included((key, LOWEST_DIGEST.clone())),
    };
    postings
        .range((lower, Bound::Unbounded))
        .take_while(move |(posted, _)| *posted == key)
        .map(|(_, id)| id)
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
            .range::<_, Digest>((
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
        posted(&self.references, reference_key(reference), after)
            .map(|id| (id, self.entries[id].assertion()))
            .filter(move |(_, assertion)| roots(&assertion.record).any(|root| root == reference))
            .take(limit)
    }

    pub fn changed_since<'a>(&'a self, base: &'a Self) -> impl Iterator<Item = &'a Digest> {
        base.entries.diff(&self.entries).map(|change| match change {
            DiffItem::Add(id, _) | DiffItem::Remove(id, _) => id,
            DiffItem::Update { new: (id, _), .. } => id,
        })
    }

    fn empty(commit: Commit, manifest: Manifest) -> Self {
        Self {
            commit,
            manifest,
            entries: OrdMap::new(),
            shards: OrdMap::new(),
            references: OrdSet::new(),
            rejections: OrdSet::new(),
        }
    }

    pub(crate) fn insert_shards(&mut self, shards: &[(&str, &[u8])]) -> Result<()> {
        let manifest = &self.manifest;
        let read = parallel(shards, |(path, bytes)| read_shard(manifest, path, bytes));
        for shard in read {
            let (shard, rows) = shard?;
            self.insert_shard(shard, rows)?;
        }
        Ok(())
    }

    fn insert_shard(&mut self, shard: Shard, rows: Vec<Row>) -> Result<()> {
        let path = &shard.path;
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
        let shard = Arc::new(shard);
        for row in rows {
            self.insert(&shard, row)?;
        }
        self.shards.insert(shard.path.clone(), shard);
        Ok(())
    }

    fn insert(&mut self, shard: &Arc<Shard>, row: Row) -> Result<()> {
        let id = &row.id;
        let entry = Entry {
            shard: Arc::clone(shard),
            span: row.span.clone(),
        };
        if let Some(existing) = self.entries.get(id) {
            let statement = |entry: &Entry| entry.assertion().record.canonical_statement();
            let detail = if statement(existing) == statement(&entry) {
                "duplicate assertion"
            } else {
                "assertion digest collision"
            };
            return Err(Error::Invalid(format!(
                "{detail} {id}: {} and {}",
                existing.shard.path, shard.path
            )));
        }
        let candidates = match row.polarity {
            Polarity::Assert => &self.rejections,
            Polarity::Reject => &self.references,
        };
        if !candidates.is_empty() {
            let meaning = LazyCell::new(|| entry.assertion().evaluated());
            let size = |keys: &BTreeSet<u64>| {
                keys.iter()
                    .map(|key| posted(candidates, *key, None).count())
                    .fold(0usize, usize::saturating_add)
            };
            let (shortlist, required) = if size(&row.left) <= size(&row.right) {
                (&row.left, &row.right)
            } else {
                (&row.right, &row.left)
            };
            let mut examined = BTreeSet::new();
            for key in shortlist {
                for other in posted(candidates, *key, None) {
                    if !examined.insert(other) {
                        continue;
                    }
                    if examined.len() > 100_000 {
                        return Err(Error::Limit("contradiction candidates for one assertion"));
                    }
                    if required
                        .iter()
                        .any(|key| candidates.contains(&(*key, other.clone())))
                        && contradicts(&meaning, &self.entries[other].assertion().evaluated())
                    {
                        return Err(Error::Invalid(format!(
                            "proved contradiction between {id} and {other}"
                        )));
                    }
                }
            }
        }
        for reference in row.references() {
            if row.polarity == Polarity::Reject {
                self.rejections.insert(reference.clone());
            }
            self.references.insert(reference);
        }
        self.entries.insert(row.id, entry);
        Ok(())
    }

    pub(crate) fn remove_shard(&mut self, path: &str) {
        for record in self
            .shards
            .remove(path)
            .iter()
            .flat_map(|shard| shard.records())
        {
            let row = Row::new(record.assertion_id(), &record);
            for reference in row.references() {
                self.references.remove(&reference);
                self.rejections.remove(&reference);
            }
            self.entries.remove(&row.id);
        }
    }
}

fn parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(items.len());
    let mut results = std::thread::scope(|scope| {
        let workers = (0..threads)
            .map(|first| {
                let work = &work;
                scope.spawn(move || {
                    (first..items.len())
                        .step_by(threads)
                        .map(|index| (index, work(&items[index])))
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("shard worker panicked"))
            .collect::<Vec<_>>()
    });
    results.sort_unstable_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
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

fn evaluate_assertion(
    manifest: &Manifest,
    path: &str,
    input: &str,
    record: Record,
) -> Result<Evaluated> {
    let meaning = evaluate_record(manifest, path, &record)?;
    Ok(Evaluated {
        assertion: Assertion {
            path: path.into(),
            text: input[record.span()].to_owned(),
            record,
        },
        fingerprint: meaning.fingerprint(),
        meaning,
    })
}

fn read_shard(manifest: &Manifest, path: &str, bytes: &[u8]) -> Result<(Shard, Vec<Row>)> {
    let (input, document) = parse_shard(path, bytes)?;
    let rows = ordered_shard_records(manifest, path, document)?
        .into_iter()
        .map(|(id, record)| {
            evaluate_record(manifest, path, &record)?;
            Ok(Row::new(id, &record))
        })
        .collect::<Result<_>>()?;
    let shard = Shard {
        path: path.to_owned(),
        text: input.to_owned(),
    };
    Ok((shard, rows))
}

fn parse_shard<'a>(path: &str, bytes: &'a [u8]) -> Result<(&'a str, Document)> {
    let input = std::str::from_utf8(bytes)
        .map_err(|_| Error::Invalid(format!("non-UTF-8 shard: {path}")))?;
    let document =
        parse_with_limits(input, SHARD_LIMITS).map_err(|diagnostic| Error::Language {
            path: path.into(),
            diagnostic,
        })?;
    Ok((input, document))
}

fn ordered_shard_records(
    manifest: &Manifest,
    path: &str,
    document: Document,
) -> Result<Vec<(Digest, Record)>> {
    let layout = manifest.layout();
    let mut entries = Vec::new();
    for record in document.into_records() {
        let id = record.assertion_id();
        layout.check_placement(path, &record, &id)?;
        if let Some((last, _)) = entries.last() {
            if last == &id {
                return Err(Error::Invalid(format!(
                    "duplicate assertion {id} in {path}"
                )));
            }
            if last > &id {
                return Err(Error::Invalid(format!(
                    "records are not in assertion ID order: {path}"
                )));
            }
        }
        entries.push((id, record));
    }
    Ok(entries)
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

    pub fn observe_revision(&mut self) -> Result<Commit> {
        let tip = self.observe_head()?;
        self.read_manifest(&tip)?;
        Ok(tip)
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

    pub fn retain_rebuild(&self, target: &Commit, retain: bool) -> Result<()> {
        self.git.retain_rebuild(target, retain)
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
        let paths = [path.to_owned()];
        let Some((_, blob)) = self
            .git
            .tree(commit, &paths)?
            .into_iter()
            .find(|(name, _)| name == path)
        else {
            return Ok(None);
        };
        let bytes = self.read_one(&blob, MAX_SHARD)?;
        let (input, doc) = parse_shard(path, &bytes)?;
        let Some(record) = doc
            .into_records()
            .into_iter()
            .find(|record| record.assertion_id() == *id)
        else {
            return Ok(None);
        };
        manifest.layout().check_placement(path, &record, id)?;
        evaluate_assertion(&manifest, path, input, record)
            .map(|evaluated| Some(evaluated.assertion))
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
                let content = self.read_one(&blob, remaining)?;
                remaining -= content.len();
                Ok((path, content))
            })
            .collect()
    }

    fn read_one(&self, blob: &Blob, limit: usize) -> Result<Vec<u8>> {
        if blob.size > limit {
            return Err(Error::Limit("Git blob size"));
        }
        Ok(self.git.read(&[blob])?.pop().expect("one requested blob"))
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

    fn load(&self, commit: &Commit, base: Option<&Snapshot>) -> Result<Snapshot> {
        let changed = base
            .map(|base| self.git.changes(base.commit(), commit))
            .transpose()?;
        let manifest = match (base, &changed) {
            (Some(base), Some(paths)) if !paths.iter().any(|path| path == "manifest.toml") => {
                base.manifest().clone()
            }
            _ => self.read_manifest(commit)?,
        };
        let incremental_base = base.filter(|base| base.manifest() == &manifest);
        let mut staged = incremental_base
            .cloned()
            .unwrap_or_else(|| Snapshot::empty(commit.clone(), manifest));
        staged.commit = commit.clone();
        let mut tree = Vec::new();
        if let (Some(_), Some(paths)) = (incremental_base, &changed) {
            for path in paths {
                if staged.manifest.layout().classify(path)? == PathKind::Shard {
                    staged.remove_shard(path);
                }
            }
            for paths in paths.chunks(64) {
                let exact: BTreeSet<_> = paths.iter().collect();
                tree.extend(
                    self.git
                        .tree(commit, paths)?
                        .into_iter()
                        .filter(|(path, _)| exact.contains(path)),
                );
            }
        } else {
            tree = self.git.tree(commit, &[])?;
        }
        tree.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        if let Some(pair) = tree.windows(2).find(|pair| pair[0].0 == pair[1].0) {
            return Err(Error::Invalid(format!("duplicate Git path {}", pair[0].0)));
        }
        let mut batch = Vec::new();
        let mut bytes = 0;
        let manifest = staged.manifest.clone();
        let layout = manifest.layout();
        for (path, blob) in &tree {
            match layout.classify(path)? {
                PathKind::Shard if blob.size <= MAX_SHARD => (),
                PathKind::Shard => return Err(Error::Limit("Git shard bytes")),
                PathKind::Other if blob.size > MAX_ANCILLARY => {
                    return Err(Error::Limit("ancillary blob size"));
                }
                _ => continue,
            }
            if !batch.is_empty() && (batch.len() == 256 || bytes + blob.size > 8 * 1024 * 1024) {
                self.apply_batch(&mut staged, &batch)?;
                batch.clear();
                bytes = 0;
            }
            batch.push((path.as_str(), blob));
            bytes += blob.size;
        }
        self.apply_batch(&mut staged, &batch)?;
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

    fn apply_batch(&self, snapshot: &mut Snapshot, paths: &[(&str, &Blob)]) -> Result<()> {
        let blobs: Vec<_> = paths.iter().map(|(_, blob)| *blob).collect();
        let contents = self.git.read(&blobs)?;
        let shards: Vec<_> = paths
            .iter()
            .zip(&contents)
            .map(|((path, _), bytes)| (*path, bytes.as_slice()))
            .collect();
        snapshot.insert_shards(&shards)
    }
}

pub fn indexed_references(record: &Record) -> BTreeSet<&NativeRef> {
    roots(record).collect()
}

fn read_manifest(git: &GitRepository, commit: &Commit) -> Result<Manifest> {
    Manifest::parse(&manifest_bytes(git, commit)?)
}

fn manifest_bytes(git: &GitRepository, commit: &Commit) -> Result<Vec<u8>> {
    let (_, blob) = git
        .tree(commit, &["manifest.toml".to_owned()])?
        .into_iter()
        .find(|(name, _)| name == "manifest.toml")
        .ok_or_else(|| Error::Invalid("missing manifest".into()))?;
    if blob.size > 64 * 1024 {
        return Err(Error::Limit("Git blob size"));
    }
    Ok(git.read(&[&blob])?.pop().expect("one requested blob"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortened_postings_agree_with_exhaustive_contradiction_checks() {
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
                    let mut insert = |text: &str| {
                        let record = parse_record(text, SHARD_LIMITS).unwrap();
                        let shard = Arc::new(Shard {
                            path: "fixture".into(),
                            text: text.into(),
                        });
                        snapshot.insert(&shard, Row::new(record.assertion_id(), &record))
                    };
                    let meaning = |text: &str| {
                        let record = parse_record(text, SHARD_LIMITS).unwrap();
                        evaluate(&record, &mut EvaluationBudget::default()).unwrap()
                    };
                    let expected = contradicts(&meaning(left), &meaning(right));
                    insert(left).unwrap();
                    assert_eq!(insert(right).is_err(), expected);
                }
            }
        }
    }
}
