mod online;

pub(crate) use online::{BackupRun, destination, run};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

pub(crate) const LAST_BACKUP: &str = ".last-backup";
const MANIFEST_PATH: &str = "backup.json";
const POSTGRESQL_MAJOR: &str = "19";
const MAX_MANIFEST_BYTES: u64 = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 100_000;
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
pub const RESTORE_MARKER: &str = ".restore-required";

#[derive(Debug, Error)]
pub enum BackupError {
    #[error("backup I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("invalid backup: {0}")]
    Invalid(&'static str),
    #[error("invalid backup manifest: {0}")]
    Manifest(#[from] serde_json::Error),
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: String,
    architecture: String,
    operating_system: String,
    postgresql_major: String,
    entries: Vec<Content>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Content {
    Directory {
        path: String,
    },
    File {
        path: String,
        size: u64,
        sha256: String,
        executable: bool,
        writable: bool,
    },
}

struct HashReader<R> {
    inner: R,
    digest: Sha256,
}

impl Content {
    fn path(&self) -> &str {
        match self {
            Self::Directory { path } | Self::File { path, .. } => path,
        }
    }
}

pub fn create(directory: &Path, destination: &Path) -> Result<(), BackupError> {
    let directory = directory.canonicalize()?;
    let _lock = crate::storage::lock_directory(&directory)?;
    if directory
        .join(crate::runtime::key_rotation::PENDING_KEY)
        .try_exists()?
    {
        return Err(BackupError::Invalid(
            "finish pending master-key rotation before backup",
        ));
    }
    if directory.join("postgres/data/postmaster.pid").exists() {
        return Err(BackupError::Invalid("PostgreSQL must be cleanly stopped"));
    }
    if fs::metadata(directory.join("master.key"))?.len() != 32
        || !directory.join("postgres/data/global/pg_control").is_file()
        || !directory.join("postgres/password").is_file()
    {
        return Err(BackupError::Invalid("incomplete embedded data directory"));
    }
    if fs::metadata(directory.join("postgres/data/PG_VERSION"))?.len() > 16 {
        return Err(BackupError::Invalid("invalid PostgreSQL major version"));
    }
    let postgresql_major = fs::read_to_string(directory.join("postgres/data/PG_VERSION"))?;
    if postgresql_major.trim() != POSTGRESQL_MAJOR {
        return Err(BackupError::Invalid("unsupported PostgreSQL major version"));
    }
    let parent = destination
        .parent()
        .ok_or(BackupError::Invalid("missing backup parent"))?
        .canonicalize()?;
    if parent.starts_with(&directory) {
        return Err(BackupError::Invalid(
            "backup output must be outside the data directory",
        ));
    }
    let recipient = std::env::var("TRAKKIN_APP_BACKUP_RECIPIENT").unwrap_or_default();
    publish(&directory, destination, &recipient)?;
    if let Err(error) = record_backup(&directory) {
        tracing::warn!(%error, "Could not record the last successful backup time");
    }
    Ok(())
}

fn publish(directory: &Path, destination: &Path, recipient: &str) -> Result<(), BackupError> {
    let parent = destination
        .parent()
        .ok_or(BackupError::Invalid("missing destination directory"))?;
    let mut entries = Vec::new();
    collect(directory, Path::new(""), &mut entries, &mut 0)?;
    let manifest = Manifest {
        schema: "trakkin.backup/v1".into(),
        architecture: std::env::consts::ARCH.into(),
        operating_system: std::env::consts::OS.into(),
        postgresql_major: POSTGRESQL_MAJOR.into(),
        entries,
    };
    validate(&manifest)?;
    let bytes = serde_json::to_vec(&manifest)?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err(BackupError::Invalid("backup manifest is too large"));
    }
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    if recipient.is_empty() {
        write_archive(directory, &manifest, &bytes, temporary.as_file_mut())?;
    } else {
        let key = recipient
            .parse::<age::pq::Recipient>()
            .map_err(|_| BackupError::Invalid("invalid age recipient"))?;
        let encryptor =
            age::Encryptor::with_recipients(std::iter::once(&key as &dyn age::Recipient))
                .map_err(|_| BackupError::Invalid("could not set up encryption"))?;
        let mut writer = encryptor.wrap_output(temporary.as_file_mut())?;
        write_archive(directory, &manifest, &bytes, &mut writer)?;
        writer.finish()?;
    }
    temporary.as_file_mut().sync_all()?;
    temporary
        .persist_noclobber(destination)
        .map_err(|error| error.error)?;
    File::open(parent)?.sync_all()?;
    Ok(())
}

fn write_archive(
    directory: &Path,
    manifest: &Manifest,
    bytes: &[u8],
    writer: impl Write,
) -> Result<(), BackupError> {
    {
        let mut archive = tar::Builder::new(writer);
        append(
            &mut archive,
            MANIFEST_PATH,
            bytes.len() as u64,
            false,
            bytes,
        )?;
        for content in &manifest.entries {
            match content {
                Content::Directory { path } => {
                    let mut header = header(0, false);
                    header.set_entry_type(tar::EntryType::Directory);
                    header.set_mode(0o700);
                    header.set_cksum();
                    archive.append_data(&mut header, Path::new("data").join(path), io::empty())?;
                }
                Content::File {
                    path,
                    size,
                    sha256,
                    executable,
                    ..
                } => {
                    let file = File::open(directory.join(path))?;
                    let mut reader = HashReader::new(file);
                    append(
                        &mut archive,
                        &format!("data/{path}"),
                        *size,
                        *executable,
                        &mut reader,
                    )?;
                    if hex::encode(reader.digest.finalize()) != *sha256 {
                        return Err(BackupError::Invalid("file changed during backup"));
                    }
                }
            }
        }
        archive.finish()?;
    }
    Ok(())
}

fn record_backup(directory: &Path) -> io::Result<()> {
    let mut stamp = tempfile::NamedTempFile::new_in(directory)?;
    write!(
        stamp,
        "{}",
        time::OffsetDateTime::now_utc().unix_timestamp()
    )?;
    stamp
        .persist(directory.join(LAST_BACKUP))
        .map_err(|error| error.error)?;
    Ok(())
}

pub fn restore(archive_path: &Path, destination: &Path) -> Result<(), BackupError> {
    let parent = destination
        .parent()
        .ok_or(BackupError::Invalid("missing restore parent"))?
        .canonicalize()?;
    if fs::symlink_metadata(destination).is_ok() {
        return Err(BackupError::Invalid("restore destination already exists"));
    }
    let archive_file = File::open(archive_path)?;
    if archive_file.metadata()?.len()
        > MAX_TOTAL_BYTES + MAX_MANIFEST_BYTES + MAX_ENTRIES as u64 * 2048
    {
        return Err(BackupError::Invalid("archive is too large"));
    }
    let mut input = BufReader::new(archive_file);
    let reader: Box<dyn Read> = if input.fill_buf()?.starts_with(b"age-encryption.org/") {
        let identity = std::env::var_os("TRAKKIN_APP_BACKUP_IDENTITY").ok_or(
            BackupError::Invalid("set TRAKKIN_APP_BACKUP_IDENTITY to the age private key file"),
        )?;
        let identity = fs::read_to_string(identity)?
            .lines()
            .find_map(|line| line.trim().parse::<age::pq::Identity>().ok())
            .ok_or(BackupError::Invalid("missing age identity"))?;
        let decryptor = age::Decryptor::new(input)
            .map_err(|_| BackupError::Invalid("invalid encrypted backup"))?;
        Box::new(
            decryptor
                .decrypt(std::iter::once(&identity as &dyn age::Identity))
                .map_err(|_| BackupError::Invalid("cannot decrypt this backup"))?,
        )
    } else {
        Box::new(input)
    };
    let mut archive = tar::Archive::new(reader);
    archive.set_ignore_zeros(true);
    let mut contents = archive.entries()?;
    let mut manifest_entry = contents
        .next()
        .ok_or(BackupError::Invalid("missing manifest"))??;
    if manifest_entry.path()?.as_ref() != Path::new(MANIFEST_PATH)
        || !manifest_entry.header().entry_type().is_file()
        || manifest_entry.size() > MAX_MANIFEST_BYTES
    {
        return Err(BackupError::Invalid("invalid manifest entry"));
    }
    let manifest: Manifest = serde_json::from_reader(&mut manifest_entry)?;
    validate(&manifest)?;
    let staging = tempfile::Builder::new()
        .prefix(".trakkin-restore-")
        .tempdir_in(&parent)?;
    private_permissions(staging.path(), true)?;
    let mut directories = vec![staging.path().to_path_buf()];
    for content in &manifest.entries {
        let mut entry = contents
            .next()
            .ok_or(BackupError::Invalid("missing backup entry"))??;
        if entry.path()?.as_ref() != Path::new("data").join(content.path()) {
            return Err(BackupError::Invalid("unexpected backup path"));
        }
        let path = staging.path().join(content.path());
        match content {
            Content::Directory { .. } => {
                if !entry.header().entry_type().is_dir() || entry.size() != 0 {
                    return Err(BackupError::Invalid("invalid directory entry"));
                }
                fs::create_dir(&path)?;
                private_permissions(&path, true)?;
                directories.push(path);
            }
            Content::File {
                size,
                sha256,
                executable,
                writable,
                ..
            } => {
                if !entry.header().entry_type().is_file() || entry.size() != *size {
                    return Err(BackupError::Invalid("invalid file entry"));
                }
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)?;
                private_permissions(&path, *executable)?;
                let mut reader = HashReader::new(&mut entry);
                let copied = io::copy(&mut reader, &mut file)?;
                if copied != *size || hex::encode(reader.digest.finalize()) != *sha256 {
                    return Err(BackupError::Invalid("backup digest mismatch"));
                }
                file.sync_all()?;
                if !writable {
                    let mut permissions = file.metadata()?.permissions();
                    permissions.set_readonly(true);
                    file.set_permissions(permissions)?;
                    file.sync_all()?;
                }
            }
        }
    }
    if contents.next().is_some() {
        return Err(BackupError::Invalid("unindexed backup content"));
    }
    if fs::read(staging.path().join("master.key"))?.len() != 32
        || fs::read_to_string(staging.path().join("postgres/data/PG_VERSION"))?.trim()
            != POSTGRESQL_MAJOR
    {
        return Err(BackupError::Invalid(
            "incompatible restored database or master key",
        ));
    }
    let mut marker = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(staging.path().join(RESTORE_MARKER))?;
    private_permissions(&staging.path().join(RESTORE_MARKER), false)?;
    marker.write_all(b"restore quarantine required\n")?;
    marker.sync_all()?;
    for directory in directories.into_iter().rev() {
        File::open(directory)?.sync_all()?;
    }
    publish_directory(staging.path(), destination)?;
    File::open(parent)?.sync_all()?;
    Ok(())
}

fn collect(
    root: &Path,
    relative: &Path,
    entries: &mut Vec<Content>,
    total: &mut u64,
) -> Result<(), BackupError> {
    let mut children = fs::read_dir(root.join(relative))?
        .take(MAX_ENTRIES + 1)
        .collect::<Result<Vec<_>, _>>()?;
    if entries.len() + children.len() > MAX_ENTRIES {
        return Err(BackupError::Invalid("too many backup entries"));
    }
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        let path = relative.join(child.file_name());
        if excluded(&path) {
            continue;
        }
        if path.components().count() > MAX_DEPTH {
            return Err(BackupError::Invalid("backup directory nesting is too deep"));
        }
        let path_text = path
            .to_str()
            .ok_or(BackupError::Invalid("non-UTF-8 backup path"))?
            .to_owned();
        let metadata = fs::symlink_metadata(child.path())?;
        if entries.len() >= MAX_ENTRIES {
            return Err(BackupError::Invalid("too many backup entries"));
        }
        if metadata.is_dir() {
            entries.push(Content::Directory { path: path_text });
            collect(root, &path, entries, total)?;
        } else if metadata.is_file() {
            *total = total
                .checked_add(metadata.len())
                .ok_or(BackupError::Invalid("backup is too large"))?;
            if *total > MAX_TOTAL_BYTES {
                return Err(BackupError::Invalid("backup is too large"));
            }
            let mut reader = HashReader::new(File::open(child.path())?);
            let size = io::copy(&mut reader, &mut io::sink())?;
            if size != metadata.len() {
                return Err(BackupError::Invalid("file changed during backup"));
            }
            #[cfg(unix)]
            let (executable, writable) = {
                let mode = metadata.permissions().mode();
                (mode & 0o100 != 0, mode & 0o200 != 0)
            };
            #[cfg(not(unix))]
            let (executable, writable) = (false, !metadata.permissions().readonly());
            entries.push(Content::File {
                path: path_text,
                size,
                sha256: hex::encode(reader.digest.finalize()),
                executable,
                writable,
            });
        } else {
            return Err(BackupError::Invalid(
                "symlinks and special files cannot be backed up",
            ));
        }
    }
    Ok(())
}

fn excluded(path: &Path) -> bool {
    if path.starts_with(".backup-staging") {
        return true;
    }
    [
        ".backup.lock",
        super::entrypoint::LISTENER,
        LAST_BACKUP,
        RESTORE_MARKER,
        "logs",
        "mapping-repositories",
        "postgres/runtime",
        "postgres/socket",
        "postgres/.pgpass",
    ]
    .iter()
    .any(|excluded| path == Path::new(excluded))
}

fn validate(manifest: &Manifest) -> Result<(), BackupError> {
    if manifest.schema != "trakkin.backup/v1"
        || manifest.postgresql_major != POSTGRESQL_MAJOR
        || manifest.architecture != std::env::consts::ARCH
        || manifest.operating_system != std::env::consts::OS
        || manifest.entries.len() > MAX_ENTRIES
    {
        return Err(BackupError::Invalid("incompatible backup manifest"));
    }
    let mut paths = BTreeSet::new();
    let mut directories = BTreeSet::from([PathBuf::new()]);
    let mut total = 0_u64;
    for entry in &manifest.entries {
        let path = Path::new(entry.path());
        if entry.path().is_empty()
            || entry.path().contains('\\')
            || entry.path().len() > 4096
            || path.components().count() > MAX_DEPTH
            || path
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
            || excluded(path)
            || !paths.insert(path.to_path_buf())
            || !directories.contains(path.parent().unwrap_or(Path::new("")))
        {
            return Err(BackupError::Invalid("invalid or duplicate backup path"));
        }
        match entry {
            Content::Directory { .. } => {
                directories.insert(path.to_path_buf());
            }
            Content::File { size, sha256, .. } => {
                if (path == Path::new("master.key") && *size != 32)
                    || (path == Path::new("postgres/data/PG_VERSION") && *size > 16)
                {
                    return Err(BackupError::Invalid(
                        "invalid persisted key or PostgreSQL version",
                    ));
                }
                total = total
                    .checked_add(*size)
                    .ok_or(BackupError::Invalid("backup is too large"))?;
                if total > MAX_TOTAL_BYTES
                    || sha256.len() != 64
                    || !sha256
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                {
                    return Err(BackupError::Invalid("invalid backup file descriptor"));
                }
            }
        }
    }
    for required in [
        "master.key",
        "postgres/password",
        "postgres/data/PG_VERSION",
        "postgres/data/global/pg_control",
    ] {
        if !manifest
            .entries
            .iter()
            .any(|entry| matches!(entry, Content::File { path, .. } if path == required))
        {
            return Err(BackupError::Invalid("incomplete embedded backup"));
        }
    }
    if paths.contains(Path::new("postgres/data/postmaster.pid")) {
        return Err(BackupError::Invalid("backup contains a running database"));
    }
    Ok(())
}

fn private_permissions(path: &Path, executable: bool) -> io::Result<()> {
    #[cfg(unix)]
    {
        fs::set_permissions(
            path,
            fs::Permissions::from_mode(if executable { 0o700 } else { 0o600 }),
        )?;
    }
    #[cfg(not(unix))]
    let _ = (path, executable);
    Ok(())
}

fn header(size: u64, executable: bool) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.set_size(size);
    header.set_mode(if executable { 0o700 } else { 0o600 });
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_cksum();
    header
}

fn append<W: Write, R: Read>(
    archive: &mut tar::Builder<W>,
    path: &str,
    size: u64,
    executable: bool,
    reader: R,
) -> io::Result<()> {
    archive.append_data(&mut header(size, executable), path, reader)
}

fn publish_directory(source: &Path, destination: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        rustix::fs::renameat_with(
            rustix::fs::CWD,
            source,
            rustix::fs::CWD,
            destination,
            rustix::fs::RenameFlags::NOREPLACE,
        )?;
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (source, destination);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "atomic restore publication is not supported on this platform",
        ))
    }
}

impl<R> HashReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            digest: Sha256::new(),
        }
    }
}

impl<R: Read> Read for HashReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.digest.update(&buffer[..count]);
        Ok(count)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn source() -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir_all(directory.path().join("postgres/data/global")).unwrap();
        fs::create_dir_all(directory.path().join("postgres/data/pg_wal/archive_status")).unwrap();
        fs::write(
            directory.path().join("postgres/data/PG_VERSION"),
            format!("{POSTGRESQL_MAJOR}\n"),
        )
        .unwrap();
        fs::write(
            directory.path().join("postgres/data/global/pg_control"),
            b"control",
        )
        .unwrap();
        fs::write(
            directory.path().join("postgres/password"),
            b"synthetic-database-password",
        )
        .unwrap();
        fs::write(directory.path().join("master.key"), [7; 32]).unwrap();
        directory
    }

    #[test]
    fn offline_backup_restores_private_state_empty_directories_and_quarantine_marker() {
        let source = source();
        let output = tempfile::tempdir().unwrap();
        fs::create_dir_all(source.path().join("providers/artifacts")).unwrap();
        fs::write(
            source.path().join("providers/artifacts/proof"),
            b"retained-proof",
        )
        .unwrap();
        fs::create_dir_all(source.path().join("mapping-repositories/source")).unwrap();
        fs::write(
            source.path().join("mapping-repositories/source/HEAD"),
            b"ref: refs/heads/main\n",
        )
        .unwrap();
        let archive = output.path().join("backup.tar");
        fs::write(source.path().join(LAST_BACKUP), "0").unwrap();
        fs::write(
            source.path().join(crate::runtime::entrypoint::LISTENER),
            "127.0.0.1:8725",
        )
        .unwrap();
        create(source.path(), &archive).unwrap();
        let recorded = fs::read_to_string(source.path().join(LAST_BACKUP)).unwrap();
        assert!(recorded.parse::<i64>().unwrap() > 0);
        let restored = output.path().join("restored");
        restore(&archive, &restored).unwrap();
        assert_eq!(fs::read(restored.join("master.key")).unwrap(), [7; 32]);
        assert_eq!(
            fs::read(restored.join("providers/artifacts/proof")).unwrap(),
            b"retained-proof"
        );
        assert!(!restored.join("mapping-repositories").exists());
        assert!(!restored.join(LAST_BACKUP).exists());
        assert!(!restored.join(crate::runtime::entrypoint::LISTENER).exists());
        assert!(
            restored
                .join("postgres/data/pg_wal/archive_status")
                .is_dir()
        );
        assert!(restored.join(RESTORE_MARKER).is_file());
        assert!(create(source.path(), &archive).is_err());
        assert!(restore(&archive, &restored).is_err());
        assert_eq!(
            fs::metadata(restored.join("master.key"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&restored).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn running_locked_symlinked_and_nested_backups_fail_closed() {
        let source = source();
        let output = tempfile::tempdir().unwrap();
        let archive = output.path().join("backup.tar");
        let lock = crate::storage::lock_directory(source.path()).unwrap();
        assert!(create(source.path(), &archive).is_err());
        drop(lock);
        fs::write(
            source.path().join("postgres/data/postmaster.pid"),
            b"running",
        )
        .unwrap();
        assert!(create(source.path(), &archive).is_err());
        fs::remove_file(source.path().join("postgres/data/postmaster.pid")).unwrap();
        assert!(create(source.path(), &source.path().join("backup.tar")).is_err());
        std::os::unix::fs::symlink(output.path(), source.path().join("external-tablespace"))
            .unwrap();
        assert!(create(source.path(), &archive).is_err());
        assert!(!archive.exists());
    }

    #[test]
    fn malformed_archives_never_publish_files_or_replace_existing_directories() {
        let source = source();
        let output = tempfile::tempdir().unwrap();
        let archive = output.path().join("backup.tar");
        create(source.path(), &archive).unwrap();
        let original = fs::read(&archive).unwrap();
        for scenario in ["missing", "extra", "symlink", "traversal", "duplicate"] {
            let mut reader = tar::Archive::new(original.as_slice());
            let mut records = reader
                .entries()
                .unwrap()
                .map(|entry| {
                    let mut entry = entry.unwrap();
                    let path = entry.path().unwrap().into_owned();
                    let header = entry.header().clone();
                    let mut bytes = Vec::new();
                    entry.read_to_end(&mut bytes).unwrap();
                    (path, header, bytes)
                })
                .collect::<Vec<_>>();
            match scenario {
                "missing" => {
                    records.pop();
                }
                "extra" => {
                    records.push((PathBuf::from("data/unindexed"), header(1, false), vec![1]));
                }
                "symlink" => {
                    let record = records
                        .iter_mut()
                        .skip(1)
                        .find(|(_, header, _)| header.entry_type().is_file())
                        .unwrap();
                    record.1.set_entry_type(tar::EntryType::Symlink);
                    record.1.set_link_name("/tmp/not-a-backup-file").unwrap();
                    record.1.set_size(0);
                    record.1.set_cksum();
                    record.2.clear();
                }
                "traversal" | "duplicate" => {
                    let mut manifest: Manifest = serde_json::from_slice(&records[0].2).unwrap();
                    let replacement = if scenario == "traversal" {
                        "../escape".into()
                    } else {
                        manifest.entries[0].path().to_owned()
                    };
                    match &mut manifest.entries[1] {
                        Content::Directory { path } | Content::File { path, .. } => {
                            *path = replacement
                        }
                    }
                    records[0].2 = serde_json::to_vec(&manifest).unwrap();
                    let manifest_size = records[0].2.len() as u64;
                    records[0].1.set_size(manifest_size);
                    records[0].1.set_cksum();
                }
                _ => unreachable!(),
            }
            let mut builder = tar::Builder::new(Vec::new());
            for (path, mut header, bytes) in records {
                builder
                    .append_data(&mut header, path, bytes.as_slice())
                    .unwrap();
            }
            fs::write(&archive, builder.into_inner().unwrap()).unwrap();
            let restored = output.path().join(scenario);
            assert!(restore(&archive, &restored).is_err(), "{scenario}");
            assert!(!restored.exists(), "{scenario}");
            assert!(!output.path().join("escape").exists());
        }
        let candidate = output.path().join("candidate");
        let existing = output.path().join("existing");
        fs::create_dir(&candidate).unwrap();
        fs::create_dir(&existing).unwrap();
        assert!(publish_directory(&candidate, &existing).is_err());
        assert!(candidate.is_dir());
        assert!(existing.is_dir());
    }

    #[test]
    fn changed_backup_bytes_are_never_published() {
        let source = source();
        let output = tempfile::tempdir().unwrap();
        let archive = output.path().join("backup.tar");
        create(source.path(), &archive).unwrap();
        let mut bytes = fs::read(&archive).unwrap();
        let offset = bytes
            .windows(32)
            .position(|window| window == [7; 32])
            .unwrap();
        bytes[offset] = 8;
        fs::write(&archive, bytes).unwrap();
        let restored = output.path().join("restored");
        assert!(restore(&archive, &restored).is_err());
        assert!(!restored.exists());
    }
}
