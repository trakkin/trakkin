use std::{
    cell::LazyCell,
    collections::BTreeSet,
    hash::{DefaultHasher, Hash, Hasher},
    ops::{Bound, Range},
    sync::{Arc, LazyLock},
};

use imbl::{OrdMap, OrdSet, ordmap::DiffItem};
use trakkin_mappings_language::{
    Digest, EvaluationBudget, Expression, Meaning, NativeRef, Polarity, Record, contradicts,
    evaluate, parse_record, parse_with_limits,
};

use super::shards::{parallel, shard_records};
use crate::{
    Commit, Error, Manifest, Result,
    layout::{SHARD_LIMITS, overlapping_leaves, shorter_leaves},
};

const MAX_CONTRADICTION_CANDIDATES: usize = 100_000;

static LOWEST_DIGEST: LazyLock<Digest> = LazyLock::new(|| {
    format!("sha256:{}", "0".repeat(64))
        .parse()
        .expect("valid digest")
});

type Postings = OrdSet<(u64, Digest)>;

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

/// Keeps the text of its records, which is many times smaller than the parsed records.
/// They are parsed again when read.
#[derive(Clone)]
pub struct Snapshot {
    commit: Commit,
    manifest: Manifest,
    entries: OrdMap<Digest, Entry>,
    pub(crate) shards: OrdMap<String, Arc<Shard>>,
    references: Postings,
    rejections: Postings,
}

pub(crate) struct Shard {
    path: String,
    pub(crate) text: String,
}

#[derive(Clone)]
struct Entry {
    shard: Arc<Shard>,
    span: Range<u32>,
}

/// What the indexes need to know about a record.
struct Row {
    id: Digest,
    span: Range<u32>,
    polarity: Polarity,
    left: BTreeSet<u64>,
    right: BTreeSet<u64>,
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
            text: self.text().into(),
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

impl Snapshot {
    pub(super) fn empty(commit: Commit, manifest: Manifest) -> Self {
        Self {
            commit,
            manifest,
            entries: OrdMap::new(),
            shards: OrdMap::new(),
            references: OrdSet::new(),
            rejections: OrdSet::new(),
        }
    }

    /// Starts the next revision from this one.
    pub(super) fn next(&self, commit: Commit) -> Self {
        Self {
            commit,
            ..self.clone()
        }
    }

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
        let subtree = path.strip_suffix(".trk").expect("validated shard path");
        let deeper = |(path, _): (&String, _)| path.starts_with(subtree);
        if shorter_leaves(path).any(|path| self.shards.contains_key(&path))
            || self
                .shards
                .range(format!("{subtree}0")..)
                .next()
                .is_some_and(deeper)
        {
            return Err(overlapping_leaves(path));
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
        self.check_contradictions(&entry, &row)?;
        for reference in row.references() {
            if row.polarity == Polarity::Reject {
                self.rejections.insert(reference.clone());
            }
            self.references.insert(reference);
        }
        self.entries.insert(row.id, entry);
        Ok(())
    }

    fn check_contradictions(&self, entry: &Entry, row: &Row) -> Result<()> {
        let candidates = match row.polarity {
            Polarity::Assert => &self.rejections,
            Polarity::Reject => &self.references,
        };
        if candidates.is_empty() {
            return Ok(());
        }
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
                if examined.len() > MAX_CONTRADICTION_CANDIDATES {
                    return Err(Error::Limit("contradiction candidates for one assertion"));
                }
                if required
                    .iter()
                    .any(|key| candidates.contains(&(*key, other.clone())))
                    && contradicts(&meaning, &self.entries[other].assertion().evaluated())
                {
                    return Err(Error::Invalid(format!(
                        "proved contradiction between {} and {other}",
                        row.id
                    )));
                }
            }
        }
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

pub fn indexed_references(record: &Record) -> BTreeSet<&NativeRef> {
    roots(record).collect()
}

pub(crate) fn evaluate_record(manifest: &Manifest, path: &str, record: &Record) -> Result<Meaning> {
    record
        .check_selections(|selection| manifest.check_selection(selection))
        .map_err(Error::in_file(path))?;
    evaluate(record, &mut EvaluationBudget::default()).map_err(Error::in_file(path))
}

pub(super) fn evaluate_assertion(
    manifest: &Manifest,
    path: &str,
    input: &str,
    record: Record,
) -> Result<Evaluated> {
    let meaning = evaluate_record(manifest, path, &record)?;
    Ok(Evaluated {
        assertion: Assertion {
            path: path.into(),
            text: input[record.span()].into(),
            record,
        },
        fingerprint: meaning.fingerprint(),
        meaning,
    })
}

fn read_shard(manifest: &Manifest, path: &str, bytes: &[u8]) -> Result<(Shard, Vec<Row>)> {
    let (text, records) = shard_records(manifest, path, bytes)?;
    let rows = records
        .into_iter()
        .map(|(id, record)| {
            evaluate_record(manifest, path, &record)?;
            Ok(Row::new(id, &record))
        })
        .collect::<Result<_>>()?;
    let shard = Shard {
        path: path.into(),
        text: text.into(),
    };
    Ok((shard, rows))
}

pub(crate) fn roots(record: &Record) -> impl Iterator<Item = &NativeRef> {
    record
        .statement()
        .selections()
        .map(|selection| &selection.root)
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

fn reference_key(reference: &NativeRef) -> u64 {
    let mut hasher = DefaultHasher::new();
    reference.hash(&mut hasher);
    hasher.finish()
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
