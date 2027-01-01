use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::{Digest, Metadata, Record, parse_record};

use crate::{
    Assertion, Error, Result, SHARD_LIMITS, Snapshot, corpus::evaluate_record,
    layout::MAX_SHARD_BYTES,
};

const MAX_PATCH_BYTES: usize = 64 * 1024 * 1024;
const MAX_RADIX_DIGITS: usize = 64;
const TARGET_SHARD_BYTES: usize = 128 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct PatchLimits {
    pub edits: usize,
    pub bytes: usize,
}

#[derive(Debug)]
pub enum Edit {
    Add {
        text: String,
    },
    Remove {
        id: Digest,
        expected: Digest,
    },
    Replace {
        id: Digest,
        expected: Digest,
        text: String,
    },
}

#[derive(Debug, Default)]
pub struct Patch {
    pub edits: Vec<Edit>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileChange {
    pub path: String,
    pub content: Option<Vec<u8>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecordVersion {
    pub path: String,
    pub revision: Digest,
    pub meaning: Digest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecordChange {
    pub id: Digest,
    pub before: Option<RecordVersion>,
    pub after: Option<RecordVersion>,
}

#[derive(Debug)]
pub struct Plan {
    pub files: Vec<FileChange>,
    pub records: Vec<RecordChange>,
}

impl Default for PatchLimits {
    fn default() -> Self {
        Self {
            edits: 1024,
            bytes: MAX_PATCH_BYTES,
        }
    }
}

impl Patch {
    pub fn plan(&self, base: &Snapshot) -> Result<Plan> {
        let (files, staged) = self.apply(base, PatchLimits::default())?;
        let version = |snapshot: &Snapshot, id| {
            snapshot.get(id).map(|current| RecordVersion {
                path: current.path.clone(),
                revision: current.record.revision().clone(),
                meaning: current.evaluated().fingerprint(),
            })
        };
        let records = staged
            .changed_since(base)
            .map(|id| RecordChange {
                id: id.clone(),
                before: version(base, id),
                after: version(&staged, id),
            })
            .collect();
        Ok(Plan { files, records })
    }

    pub(crate) fn apply(
        &self,
        base: &Snapshot,
        limits: PatchLimits,
    ) -> Result<(Vec<FileChange>, Snapshot)> {
        if self.edits.len() > limits.edits {
            return Err(Error::Limit("patch edits"));
        }
        let input_bytes = self.edits.iter().try_fold(0usize, |sum, edit| {
            let size = match edit {
                Edit::Add { text } | Edit::Replace { text, .. } => text.len(),
                Edit::Remove { .. } => 0,
            };
            sum.checked_add(size).filter(|&total| total <= limits.bytes)
        });
        if input_bytes.is_none() {
            return Err(Error::Limit("patch input bytes"));
        }
        let mut file_budget = limits.bytes;
        let mut seen = BTreeSet::new();
        let mut shards = BTreeMap::new();
        let mut files = Vec::new();
        let mut staged = base.clone();
        for edit in &self.edits {
            let (id, path, text) = match edit {
                Edit::Add { text } => {
                    let record = patch_record(text)?;
                    let id = record.assertion_id();
                    if let Some(current) = base.get(&id) {
                        if current.record.canonical_statement() != record.canonical_statement() {
                            return Err(Error::Invalid(format!(
                                "assertion digest collision: {id}"
                            )));
                        }
                        let meaning = evaluate_record(base.manifest(), "patch", &record)?;
                        if same_metadata(current.record.metadata(), record.metadata())
                            && current.evaluated() == meaning
                        {
                            unique(&mut seen, &id)?;
                            continue;
                        }
                        return Err(Error::Conflict(format!(
                            "{id} already exists with different content"
                        )));
                    }
                    let path = target_path(base, &shards, &record, &id);
                    (id, path, Some(record.format()))
                }
                Edit::Remove { id, expected } => {
                    let current = expected_record(base, id, expected)?;
                    (id.clone(), current.path, None)
                }
                Edit::Replace { id, expected, text } => {
                    let current = expected_record(base, id, expected)?;
                    let record = patch_record(text)?;
                    if record.assertion_id() != *id {
                        return Err(Error::Conflict(format!(
                            "replacement changes the statement of {id}, remove it and add the new one"
                        )));
                    }
                    if current.record.canonical_statement() != record.canonical_statement() {
                        return Err(Error::Invalid(format!("assertion digest collision: {id}")));
                    }
                    let text = record.format();
                    if text == current.text {
                        unique(&mut seen, id)?;
                        continue;
                    }
                    (id.clone(), current.path, Some(text))
                }
            };
            unique(&mut seen, &id)?;
            let records = shards.entry(path.clone()).or_insert_with(|| {
                base.shards
                    .get(&path)
                    .into_iter()
                    .flat_map(|shard| {
                        shard.records().map(|record| {
                            let text = String::from(&shard.text[record.span()]);
                            (record.assertion_id(), text)
                        })
                    })
                    .collect::<BTreeMap<_, _>>()
            });
            if let Some(text) = text {
                records.insert(id, text);
            } else {
                records.remove(&id);
            }
        }
        for (path, records) in shards {
            staged.remove_shard(&path);
            let mut split = BTreeMap::new();
            partition(&path, records, &mut split)?;
            if base.shards.contains_key(&path) && !split.contains_key(&path) {
                files.push(FileChange {
                    path,
                    content: None,
                });
            }
            for (path, content) in split {
                spend(&mut file_budget, content.len())?;
                files.push(FileChange {
                    path,
                    content: Some(content),
                });
            }
        }
        let written: Vec<_> = files
            .iter()
            .filter_map(|file| Some((file.path.as_str(), file.content.as_deref()?)))
            .collect();
        staged.insert_shards(&written)?;
        files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok((files, staged))
    }
}

fn spend(budget: &mut usize, bytes: usize) -> Result<()> {
    *budget = budget
        .checked_sub(bytes)
        .ok_or(Error::Limit("planned patch file bytes"))?;
    Ok(())
}

fn same_metadata(left: &Metadata, right: &Metadata) -> bool {
    let mut left_annotations: Vec<_> = left.annotations.iter().collect();
    let mut right_annotations: Vec<_> = right.annotations.iter().collect();
    left_annotations.sort_unstable();
    right_annotations.sort_unstable();
    left.comments == right.comments && left_annotations == right_annotations
}

fn unique(seen: &mut BTreeSet<Digest>, id: &Digest) -> Result<()> {
    if !seen.insert(id.clone()) {
        return Err(Error::Conflict(format!("multiple edits for {id}")));
    }
    Ok(())
}

fn expected_record(base: &Snapshot, id: &Digest, expected: &Digest) -> Result<Assertion> {
    let current = base
        .get(id)
        .ok_or_else(|| Error::Conflict(format!("{id} was removed")))?;
    if current.record.revision() != expected {
        return Err(Error::Conflict(format!(
            "{id} changed since the draft was created"
        )));
    }
    Ok(current)
}

fn patch_record(text: &str) -> Result<Record> {
    parse_record(text, SHARD_LIMITS).map_err(Error::in_file("patch"))
}

/// Picks the shard that already covers an assertion, or a new one that overlaps no other.
fn target_path(
    base: &Snapshot,
    shards: &BTreeMap<String, BTreeMap<Digest, String>>,
    record: &Record,
    id: &Digest,
) -> String {
    let hex = id.hex();
    let prefix = base.manifest().layout().placement(record);
    let path = |digits: usize| format!("{prefix}{}.trk", &hex[..digits]);
    let covers = |path: &String| base.shards.contains_key(path) || shards.contains_key(path);
    if let Some(path) = (0..=MAX_RADIX_DIGITS).rev().map(path).find(covers) {
        return path;
    }
    let is_free = |digits: &usize| {
        let subtree = format!("{prefix}{}", &hex[..*digits]);
        base.shards
            .range(subtree.clone()..)
            .next()
            .is_none_or(|(path, _)| !path.starts_with(&subtree))
    };
    path(
        (0..MAX_RADIX_DIGITS)
            .find(is_free)
            .unwrap_or(MAX_RADIX_DIGITS),
    )
}

fn partition(
    path: &str,
    records: BTreeMap<Digest, String>,
    output: &mut BTreeMap<String, Vec<u8>>,
) -> Result<()> {
    if records.is_empty() {
        return Ok(());
    }
    let bytes: usize = records.values().map(String::len).sum::<usize>() + records.len() - 1;
    if bytes <= TARGET_SHARD_BYTES || records.len() == 1 {
        if bytes > MAX_SHARD_BYTES {
            return Err(Error::Limit("patch shard size"));
        }
        let count = records.len();
        let mut blob = Vec::with_capacity(bytes);
        for (index, text) in records.into_values().enumerate() {
            blob.extend_from_slice(text.as_bytes());
            if index + 1 < count {
                if !text.ends_with('\n') {
                    return Err(Error::Conflict(
                        "cannot preserve the revision of a record missing its final newline".into(),
                    ));
                }
                blob.push(b'\n');
            }
        }
        output.insert(path.into(), blob);
        return Ok(());
    }
    let prefix = path.strip_suffix(".trk").expect("shard");
    let depth = prefix.rsplit_once('/').expect("shard leaf").1.len() - 1;
    if depth >= MAX_RADIX_DIGITS {
        return Err(Error::Limit("shard subdivision depth"));
    }
    let mut children = BTreeMap::<_, BTreeMap<_, _>>::new();
    for (id, text) in records {
        children
            .entry(id.hex().as_bytes()[depth] as char)
            .or_default()
            .insert(id, text);
    }
    for (digit, records) in children {
        partition(&format!("{prefix}{digit}.trk"), records, output)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
