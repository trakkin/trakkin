use std::{
    collections::{BTreeMap, BTreeSet},
    str, thread,
};

use trakkin_mappings_language::{Digest, Document, Record, parse_with_limits};

use crate::{
    Commit, Error, GitRepository, Manifest, Result,
    git::Blob,
    layout::{Layout, MAX_ANCILLARY_BYTES, MAX_SHARD_BYTES, PathKind, SHARD_LIMITS},
};

const MAX_BATCH_BYTES: usize = 8 * 1024 * 1024;
const MAX_BATCH_SHARDS: usize = 256;
const MAX_FOLDERS_PER_CALL: usize = 32;
const MAX_PATHS_PER_CALL: usize = 64;

/// Shards of a revision by path, with nothing in place of a deleted one.
pub(super) type ShardBlobs = BTreeMap<String, Option<Blob>>;

pub(super) fn all_shards(
    git: &GitRepository,
    layout: Layout<'_>,
    commit: &Commit,
) -> Result<ShardBlobs> {
    let mut tree = git.tree(commit, &[])?;
    tree.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    if let Some(pair) = tree.windows(2).find(|pair| pair[0].0 == pair[1].0) {
        return Err(Error::Invalid(format!("duplicate Git path {}", pair[0].0)));
    }
    layout.check_leaves(tree.iter().map(|(path, _)| path.as_str()))?;
    let mut shards = ShardBlobs::new();
    for (path, blob) in tree {
        if check_entry(layout, &path, &blob)? == PathKind::Shard {
            shards.insert(path, Some(blob));
        }
    }
    Ok(shards)
}

/// Picks the shards among `paths`, which changed since a revision with the same layout.
pub(super) fn changed_shards(
    git: &GitRepository,
    layout: Layout<'_>,
    commit: &Commit,
    paths: &[String],
) -> Result<ShardBlobs> {
    let mut blobs = blobs_at(git, commit, paths)?;
    let mut shards = ShardBlobs::new();
    let mut folders = BTreeSet::new();
    for path in paths {
        let blob = blobs.remove(path);
        let kind = match &blob {
            Some(blob) => check_entry(layout, path, blob)?,
            None => layout.classify(path).unwrap_or(PathKind::Other),
        };
        if kind == PathKind::Shard {
            folders.extend(path.rsplit_once('/').map(|(folder, _)| folder.to_owned()));
            shards.insert(path.clone(), blob);
        }
    }
    let folders: Vec<_> = folders.into_iter().collect();
    for folders in folders.chunks(MAX_FOLDERS_PER_CALL) {
        let siblings = git.tree(commit, folders)?;
        layout.check_leaves(siblings.iter().map(|(path, _)| path.as_str()))?;
    }
    Ok(shards)
}

pub(super) fn blobs_at(
    git: &GitRepository,
    commit: &Commit,
    paths: &[String],
) -> Result<BTreeMap<String, Blob>> {
    let mut blobs = BTreeMap::new();
    for paths in paths.chunks(MAX_PATHS_PER_CALL) {
        let tree = git.tree(commit, paths)?;
        blobs.extend(tree.into_iter().filter(|(path, _)| paths.contains(path)));
    }
    Ok(blobs)
}

/// Takes the next shards off `pending` and reads them together. Deleted ones have no content.
pub(super) fn read_batch(
    git: &GitRepository,
    pending: &mut ShardBlobs,
) -> Result<Vec<(String, Option<Vec<u8>>)>> {
    let mut batch = Vec::new();
    let mut bytes = 0;
    while let Some(shard) = pending.first_entry() {
        let size = shard.get().as_ref().map_or(0, |blob| blob.size);
        if !batch.is_empty() && (batch.len() == MAX_BATCH_SHARDS || bytes + size > MAX_BATCH_BYTES)
        {
            break;
        }
        bytes += size;
        batch.push(shard.remove_entry());
    }
    let blobs: Vec<_> = batch.iter().filter_map(|(_, blob)| blob.as_ref()).collect();
    let mut contents = git.read(&blobs)?.into_iter();
    Ok(batch
        .into_iter()
        .map(|(path, blob)| (path, blob.and_then(|_| contents.next())))
        .collect())
}

/// Returns the text of a shard and its records by assertion ID.
pub(super) fn shard_records<'a>(
    manifest: &Manifest,
    path: &str,
    bytes: &'a [u8],
) -> Result<(&'a str, Vec<(Digest, Record)>)> {
    let (text, document) = parse_shard(path, bytes)?;
    let layout = manifest.layout();
    let mut records = Vec::new();
    for record in document.into_records() {
        let id = record.assertion_id();
        layout.check_placement(path, &record, &id)?;
        if let Some((last, _)) = records.last() {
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
        records.push((id, record));
    }
    Ok((text, records))
}

pub(super) fn parse_shard<'a>(path: &str, bytes: &'a [u8]) -> Result<(&'a str, Document)> {
    let text =
        str::from_utf8(bytes).map_err(|_| Error::Invalid(format!("non-UTF-8 shard: {path}")))?;
    let document = parse_with_limits(text, SHARD_LIMITS).map_err(Error::in_file(path))?;
    Ok((text, document))
}

pub(super) fn parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(items.len());
    let mut results = thread::scope(|scope| {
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

fn check_entry(layout: Layout<'_>, path: &str, blob: &Blob) -> Result<PathKind> {
    let kind = layout.classify(path)?;
    match kind {
        PathKind::Shard if blob.size > MAX_SHARD_BYTES => Err(Error::Limit("Git shard bytes")),
        PathKind::Other if blob.size > MAX_ANCILLARY_BYTES => {
            Err(Error::Limit("ancillary blob size"))
        }
        _ => Ok(kind),
    }
}
