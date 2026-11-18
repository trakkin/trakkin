use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    io::{self, SeekFrom},
    path::PathBuf,
};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};
use tokio::{
    fs::File,
    io::{AsyncBufReadExt, AsyncSeekExt, BufReader},
};

pub const MAXIMUM_LOG_FILE_BYTES: u64 = 8 * 1024 * 1024;
pub const RETAINED_LOG_ARCHIVES: usize = 7;
pub const LOG_FILENAME: &str = "trakkin.jsonl";
const MAXIMUM_RECORD_BYTES: usize = 1024 * 1024;
const MAXIMUM_TAIL_RECORDS: usize = 1_000;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LogRecord {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cursor: String,
    pub timestamp: String,
    pub level: String,
    pub target: String,
    pub fields: BTreeMap<String, Box<RawValue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub span: Option<BTreeMap<String, Box<RawValue>>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<BTreeMap<String, Box<RawValue>>>,
}

#[derive(Debug, thiserror::Error)]
pub enum LogReadError {
    #[error("log cursor is invalid or no longer retained")]
    Cursor,
    #[error("retained diagnostic logs could not be read")]
    Io(#[from] io::Error),
}

pub struct LogPage {
    pub entries: Vec<LogRecord>,
    pub has_more_before: bool,
    pub has_more_after: bool,
}

pub enum LogTail {
    Entries(Vec<LogRecord>),
    Reset,
}

#[derive(Clone)]
pub struct LogStore {
    directory: PathBuf,
}

struct RetainedFile {
    file: File,
    identity: String,
    length: u64,
}

struct LogReader {
    reader: BufReader<File>,
    identity: String,
    position: u64,
    length: u64,
}

impl LogReader {
    async fn new(mut retained: RetainedFile, offset: u64) -> Result<Self, LogReadError> {
        retained.file.seek(SeekFrom::Start(offset)).await?;
        Ok(Self {
            reader: BufReader::new(retained.file),
            identity: retained.identity,
            position: offset,
            length: retained.length,
        })
    }

    async fn next(&mut self) -> Result<Option<LogRecord>, LogReadError> {
        while self.position < self.length {
            let start = self.position;
            let mut line = Vec::new();
            let mut oversized = false;
            let mut complete = false;
            while self.position < self.length {
                let available = self.reader.fill_buf().await?;
                if available.is_empty() {
                    break;
                }
                let remaining = usize::try_from(self.length - self.position).unwrap_or(usize::MAX);
                let available = &available[..available.len().min(remaining)];
                let consumed = available
                    .iter()
                    .position(|byte| *byte == b'\n')
                    .map_or(available.len(), |index| index + 1);
                complete = available[consumed - 1] == b'\n';
                if !oversized {
                    if line.len().saturating_add(consumed) > MAXIMUM_RECORD_BYTES {
                        oversized = true;
                        line.clear();
                    } else {
                        line.extend_from_slice(&available[..consumed]);
                    }
                }
                self.reader.consume(consumed);
                self.position += consumed as u64;
                if complete {
                    break;
                }
            }
            if !complete {
                return Ok(None);
            }
            if !oversized && let Ok(mut record) = serde_json::from_slice::<LogRecord>(&line) {
                record.cursor = format!(
                    "v1:{}:{start:x}:{}",
                    self.identity,
                    hex::encode(Sha256::digest(&line))
                );
                return Ok(Some(record));
            }
        }
        Ok(None)
    }
}

impl LogStore {
    pub fn new(data_directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: data_directory.into().join("logs"),
        }
    }

    async fn files(&self) -> Result<Vec<RetainedFile>, LogReadError> {
        let mut files = Vec::new();
        let mut seen = HashSet::new();
        for archive in (0..=RETAINED_LOG_ARCHIVES).rev() {
            let name = if archive == 0 {
                LOG_FILENAME.to_owned()
            } else {
                format!("{LOG_FILENAME}.{archive}")
            };
            let file = match File::open(self.directory.join(name)).await {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            let metadata = file.metadata().await?;
            let identity = file_identity(&metadata)?;
            if seen.insert(identity.clone()) {
                files.push(RetainedFile {
                    file,
                    identity,
                    length: metadata.len(),
                });
            }
        }
        Ok(files)
    }

    #[cfg(test)]
    async fn records(&self) -> Result<Vec<LogRecord>, LogReadError> {
        let mut records = Vec::new();
        for file in self.files().await? {
            let mut reader = LogReader::new(file, 0).await?;
            while let Some(record) = reader.next().await? {
                records.push(record);
            }
        }
        Ok(records)
    }

    pub async fn export(
        &self,
    ) -> Result<
        impl futures_util::Stream<Item = Result<Vec<u8>, LogReadError>> + Send + 'static,
        LogReadError,
    > {
        let files: VecDeque<_> = self.files().await?.into();
        Ok(futures_util::stream::try_unfold(
            (files, None::<LogReader>),
            |(mut files, mut reader)| async move {
                loop {
                    if let Some(active) = &mut reader
                        && let Some(mut record) = active.next().await?
                    {
                        record.cursor.clear();
                        let mut line = serde_json::to_vec(&record).map_err(io::Error::other)?;
                        line.push(b'\n');
                        return Ok(Some((line, (files, reader))));
                    }
                    match files.pop_front() {
                        Some(file) => reader = Some(LogReader::new(file, 0).await?),
                        None => return Ok(None),
                    }
                }
            },
        ))
    }

    pub async fn page(
        &self,
        before: Option<&str>,
        after: Option<&str>,
        limit: usize,
    ) -> Result<LogPage, LogReadError> {
        let mut entries = VecDeque::new();
        let mut total: usize = 0;
        let mut boundary = None;
        for file in self.files().await? {
            let mut reader = LogReader::new(file, 0).await?;
            while let Some(record) = reader.next().await? {
                let selected = if let Some(before) = before {
                    if record.cursor == before {
                        boundary = Some(total);
                        false
                    } else {
                        boundary.is_none()
                    }
                } else if let Some(after) = after {
                    if record.cursor == after {
                        boundary = Some(total);
                        false
                    } else {
                        boundary.is_some()
                    }
                } else {
                    true
                };
                if selected {
                    if after.is_some() {
                        if entries.len() < limit {
                            entries.push_back(record);
                        }
                    } else {
                        entries.push_back(record);
                        if entries.len() > limit {
                            entries.pop_front();
                        }
                    }
                }
                total += 1;
            }
        }
        let (start, end) = if before.is_some() {
            let end = boundary.ok_or(LogReadError::Cursor)?;
            (end.saturating_sub(limit), end)
        } else if after.is_some() {
            let start = boundary.ok_or(LogReadError::Cursor)? + 1;
            (start, start.saturating_add(limit).min(total))
        } else {
            (total.saturating_sub(limit), total)
        };
        Ok(LogPage {
            entries: entries.into(),
            has_more_before: start > 0,
            has_more_after: end < total,
        })
    }

    pub async fn tail(&self, after: &str) -> Result<LogTail, LogReadError> {
        let mut parts = after.split(':');
        let (Some("v1"), Some(identity), Some(offset), Some(digest), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err(LogReadError::Cursor);
        };
        if identity.len() != 64 || digest.len() != 64 || offset.len() > 16 {
            return Err(LogReadError::Cursor);
        }
        let offset = u64::from_str_radix(offset, 16).map_err(|_| LogReadError::Cursor)?;
        let files = self.files().await?;
        let Some(index) = files.iter().position(|file| file.identity == identity) else {
            return Ok(LogTail::Reset);
        };
        let mut files = files.into_iter().skip(index);
        let current = files.next().expect("located retained file");
        if offset >= current.length {
            return Ok(LogTail::Reset);
        }
        let mut reader = LogReader::new(current, offset).await?;
        let Some(record) = reader.next().await? else {
            return Ok(LogTail::Reset);
        };
        if record.cursor != after {
            return Ok(LogTail::Reset);
        }
        let mut records = Vec::new();
        loop {
            while let Some(record) = reader.next().await? {
                records.push(record);
                if records.len() == MAXIMUM_TAIL_RECORDS {
                    return Ok(LogTail::Entries(records));
                }
            }
            match files.next() {
                Some(file) => reader = LogReader::new(file, 0).await?,
                None => break,
            }
        }
        Ok(LogTail::Entries(records))
    }
}

fn file_identity(metadata: &std::fs::Metadata) -> Result<String, io::Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(hex::encode(Sha256::digest(
            format!(
                "{}:{}:{:?}",
                metadata.dev(),
                metadata.ino(),
                metadata.created().ok()
            )
            .as_bytes(),
        )))
    }
    #[cfg(not(unix))]
    {
        Ok(hex::encode(Sha256::digest(
            format!("{:?}", metadata.created()?).as_bytes(),
        )))
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write};

    use super::*;

    #[tokio::test]
    async fn tail_preserves_duplicate_events_and_survives_rotation() {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir(directory.path().join("logs")).unwrap();
        let path = directory.path().join("logs/trakkin.jsonl");
        let event = b"{\"timestamp\":\"2026-11-05T00:00:00Z\",\"level\":\"INFO\",\"target\":\"trakkin\",\"fields\":{\"message\":\"Repeated event\"}}\n";
        fs::write(&path, event.repeat(2)).unwrap();
        let store = LogStore::new(directory.path());
        let initial = store.records().await.unwrap();
        assert_eq!(initial.len(), 2);
        assert_ne!(initial[0].cursor, initial[1].cursor);
        let LogTail::Entries(next) = store.tail(&initial[0].cursor).await.unwrap() else {
            panic!("cursor should be retained");
        };
        assert_eq!(next.len(), 1);
        fs::rename(&path, directory.path().join("logs/trakkin.jsonl.1")).unwrap();
        fs::write(&path, event).unwrap();
        let LogTail::Entries(next) = store.tail(&initial[1].cursor).await.unwrap() else {
            panic!("rotated cursor should remain valid");
        };
        assert_eq!(next.len(), 1);
        let newest = next[0].cursor.clone();
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(&event[..event.len() - 1]).unwrap();
        let LogTail::Entries(next) = store.tail(&newest).await.unwrap() else {
            panic!("cursor should be retained");
        };
        assert!(next.is_empty());
        file.write_all(b"\n").unwrap();
        let LogTail::Entries(next) = store.tail(&newest).await.unwrap() else {
            panic!("cursor should be retained");
        };
        assert_eq!(next.len(), 1);
        let after_partial = next[0].cursor.clone();
        file.write_all(&vec![b'x'; MAXIMUM_RECORD_BYTES + 1])
            .unwrap();
        file.write_all(b"\n").unwrap();
        file.write_all(event).unwrap();
        let LogTail::Entries(recovered) = store.tail(&after_partial).await.unwrap() else {
            panic!("cursor should remain valid after an oversized record");
        };
        assert_eq!(recovered.len(), 1);
        fs::remove_file(directory.path().join("logs/trakkin.jsonl.1")).unwrap();
        assert!(matches!(
            store.tail(&initial[0].cursor).await.unwrap(),
            LogTail::Reset
        ));
        drop(file);
        fs::write(&path, event.repeat(MAXIMUM_TAIL_RECORDS + 3)).unwrap();
        let first = store
            .page(None, None, MAXIMUM_TAIL_RECORDS + 3)
            .await
            .unwrap();
        let LogTail::Entries(batch) = store.tail(&first.entries[0].cursor).await.unwrap() else {
            panic!("catch-up cursor should remain valid");
        };
        assert_eq!(batch.len(), MAXIMUM_TAIL_RECORDS);
        let LogTail::Entries(remainder) = store.tail(&batch.last().unwrap().cursor).await.unwrap()
        else {
            panic!("batched catch-up should resume after the last delivered event");
        };
        assert_eq!(remainder.len(), 2);
        assert_eq!(
            remainder.last().unwrap().cursor,
            first.entries.last().unwrap().cursor
        );
    }
}
