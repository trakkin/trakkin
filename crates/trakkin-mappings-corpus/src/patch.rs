use std::collections::{BTreeMap, BTreeSet};

use trakkin_mappings_language::{Digest, Limits, Metadata, parse_with_limits};

use crate::{Assertion, Error, Result, Snapshot, corpus::evaluate_record, layout::MAX_SHARD};

const TARGET_SHARD: usize = 128 * 1024;
const MAX_PATCH_BYTES: usize = 64 * 1024 * 1024;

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
    pub token: Digest,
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
                token: current.record.revision().clone(),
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
                    let record = record(text)?;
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
                    let hex = id.hex();
                    let prefix = base.manifest().layout().placement(&record);
                    let path = match (0..=64).rev().find_map(|n| {
                        let path = format!("{prefix}{}.trk", &hex[..n]);
                        (base.shards.contains_key(&path) || shards.contains_key(&path))
                            .then_some(path)
                    }) {
                        Some(path) => path,
                        None => {
                            let n = (0..=64)
                                .find(|n| {
                                    let subtree = format!("{prefix}{}", &hex[..*n]);
                                    !base
                                        .shards
                                        .range(subtree.clone()..)
                                        .next()
                                        .is_some_and(|(path, _)| path.starts_with(&subtree))
                                })
                                .unwrap_or(64);
                            format!("{prefix}{}.trk", &hex[..n])
                        }
                    };
                    (id, path, Some(record.format()))
                }
                Edit::Remove { id, expected } => {
                    let current = expected_record(base, id, expected)?;
                    (id.clone(), current.path, None)
                }
                Edit::Replace { id, expected, text } => {
                    let current = expected_record(base, id, expected)?;
                    let record = record(text)?;
                    if record.assertion_id() != *id {
                        return Err(Error::Conflict(format!(
                            "replacement changes proposition {id}; remove and add instead"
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
                            let text = shard.text[record.span()].to_owned();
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

fn record(text: &str) -> Result<trakkin_mappings_language::Record> {
    let parsed = parse_with_limits(
        text,
        Limits {
            bytes: MAX_SHARD,
            records: 1,
            selections_per_record: 256,
        },
    )
    .map_err(|diagnostic| Error::Language {
        path: "patch".into(),
        diagnostic,
    })?;
    parsed
        .into_records()
        .pop()
        .ok_or_else(|| Error::Invalid("empty patch record".into()))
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
    if bytes <= TARGET_SHARD || records.len() == 1 {
        if bytes > MAX_SHARD {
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
        output.insert(path.to_owned(), blob);
        return Ok(());
    }
    let prefix = path.strip_suffix(".trk").expect("shard");
    let depth = prefix.rsplit_once('/').expect("shard leaf").1.len() - 1;
    if depth >= 64 {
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
