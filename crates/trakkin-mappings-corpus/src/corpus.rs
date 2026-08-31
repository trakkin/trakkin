use std::{
    collections::{BTreeMap, BTreeSet},
    ops::{Bound, Range},
    sync::Arc,
};

use trakkin_mappings_language::{
    Digest, EvaluationBudget, Meaning, NativeRef, Record, evaluate, parse_record, parse_with_limits,
};

use crate::{
    Commit, Error, GitRepository, Manifest, Result,
    layout::{MAX_SHARD, PathKind, SHARD_LIMITS},
};

#[derive(Debug)]
pub struct Assertion {
    pub path: String,
    pub text: String,
    pub record: Record,
}

// Parsed records are many times larger than their text, so they are parsed again when read.
pub struct Snapshot {
    commit: Commit,
    manifest: Manifest,
    entries: BTreeMap<Digest, Entry>,
    references: BTreeMap<NativeRef, BTreeSet<Digest>>,
}

struct Shard {
    path: String,
    text: String,
}

struct Entry {
    shard: Arc<Shard>,
    span: Range<u32>,
}

pub struct Corpus {
    git: GitRepository,
    branch: String,
    expected_instance: String,
    visible: Option<Arc<Snapshot>>,
}

impl Assertion {
    pub fn evaluated(&self) -> Meaning {
        evaluate(&self.record, &mut EvaluationBudget::default())
            .expect("indexed assertions were evaluated when loaded")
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

    fn empty(commit: Commit, manifest: Manifest) -> Self {
        Self {
            commit,
            manifest,
            entries: BTreeMap::new(),
            references: BTreeMap::new(),
        }
    }

    fn insert_shard(&mut self, path: &str, bytes: &[u8]) -> Result<()> {
        let input = std::str::from_utf8(bytes)
            .map_err(|_| Error::Invalid(format!("non-UTF-8 shard: {path}")))?;
        let error = |diagnostic| Error::Language {
            path: path.into(),
            diagnostic,
        };
        let document = parse_with_limits(input, SHARD_LIMITS).map_err(error)?;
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
            record
                .check_selections(|selection| self.manifest.check_selection(selection))
                .map_err(error)?;
            evaluate(&record, &mut EvaluationBudget::default()).map_err(error)?;
            self.insert(&shard, id.clone(), &record)?;
            last = Some(id);
        }
        Ok(())
    }

    fn insert(&mut self, shard: &Arc<Shard>, id: Digest, record: &Record) -> Result<()> {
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
        for selection in record.statement().selections() {
            self.references
                .entry(selection.root.clone())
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
}

impl Corpus {
    pub fn local_inferred(git: GitRepository, branch: &str) -> Result<Self> {
        let commit = git.head(branch)?;
        let manifest = read_manifest(&git, &commit)?;
        Self::local(git, branch, &manifest.instance)
    }

    pub fn local(git: GitRepository, branch: &str, expected_instance: &str) -> Result<Self> {
        crate::git::check_branch(branch)?;
        Ok(Self {
            git,
            branch: branch.into(),
            expected_instance: expected_instance.into(),
            visible: None,
        })
    }

    pub fn visible(&self) -> Option<Arc<Snapshot>> {
        self.visible.clone()
    }

    pub fn refresh(&mut self) -> Result<Arc<Snapshot>> {
        let commit = self.git.head(&self.branch)?;
        if let Some(base) = &self.visible
            && base.commit() == &commit
        {
            return Ok(Arc::clone(base));
        }
        let staged = Arc::new(self.load(&commit)?);
        self.visible = Some(Arc::clone(&staged));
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
