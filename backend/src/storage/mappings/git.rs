use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use tokio::{sync::mpsc, task::JoinHandle};
use trakkin_mappings_corpus::{
    Changes, Commit, Error, GitRepository, GitTransport, RemoteBranch, ShardChange,
};
use uuid::Uuid;

use super::{
    ApplicationError, invalid_request,
    records::{Entry, claim_id},
};

const BUFFERED_BATCHES: usize = 2;

pub(super) struct GitCache {
    directory: PathBuf,
}

pub(super) struct Update {
    pub(super) revision: String,
    pub(super) instance: String,
    pub(super) complete: bool,
    batches: mpsc::Receiver<Batch>,
    reader: Option<JoinHandle<(Result<(), ApplicationError>, CacheLock)>>,
}

struct CacheLock {
    path: PathBuf,
    _file: fs::File,
}

pub(super) struct Batch {
    pub(super) changed: Vec<Entry>,
    pub(super) removed: Vec<String>,
}

impl Update {
    pub(super) async fn next(&mut self) -> Result<Option<Batch>, ApplicationError> {
        if let Some(batch) = self.batches.recv().await {
            return Ok(Some(batch));
        }
        let Some(reader) = self.reader.take() else {
            return Ok(None);
        };
        let (read, cache) = reader.await.map_err(git_error)?;
        tokio::task::spawn_blocking(move || collect_garbage(&cache.path));
        read.map(|()| None)
    }
}

impl From<Vec<ShardChange>> for Batch {
    fn from(shards: Vec<ShardChange>) -> Self {
        let threads = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(shards.len())
            .max(1);
        let mut entries = std::thread::scope(|scope| {
            let workers = (0..threads)
                .map(|first| {
                    let shards = &shards;
                    scope.spawn(move || {
                        (first..shards.len())
                            .step_by(threads)
                            .map(|index| {
                                let entries = shards[index]
                                    .changed
                                    .iter()
                                    .map(Entry::from_assertion)
                                    .collect::<Vec<_>>();
                                (index, entries)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect::<Vec<_>>();
            workers
                .into_iter()
                .flat_map(|worker| worker.join().expect("mapping entry conversion panicked"))
                .collect::<Vec<_>>()
        });
        entries.sort_unstable_by_key(|(index, _)| *index);
        Self {
            changed: entries
                .into_iter()
                .flat_map(|(_, entries)| entries)
                .collect(),
            removed: shards
                .iter()
                .flat_map(|shard| shard.removed.iter().map(claim_id))
                .collect(),
        }
    }
}

pub(super) fn normalize_url(url: &str, branch: &str) -> Result<String, ApplicationError> {
    Ok(remote(url, branch)?.url().to_owned())
}

fn remote(url: &str, branch: &str) -> Result<RemoteBranch, ApplicationError> {
    RemoteBranch::new(
        url.trim(),
        &format!("refs/heads/{branch}"),
        GitTransport::HttpsOrLoopbackHttp,
    )
    .map_err(|error| invalid_request(&error.to_string()))
}

impl GitCache {
    pub(super) async fn open(directory: PathBuf) -> Result<Self, ApplicationError> {
        tokio::fs::create_dir_all(&directory)
            .await
            .map_err(git_error)?;
        Ok(Self { directory })
    }

    pub(super) async fn fetch(
        &self,
        id: &str,
        url: &str,
        branch: &str,
        applied: Option<&str>,
    ) -> Result<Option<Update>, ApplicationError> {
        let path = self.path(id)?;
        let remote = remote(url, branch)?;
        let applied = applied
            .map(str::parse::<Commit>)
            .transpose()
            .map_err(git_error)?;
        let opened = {
            let path = path.clone();
            tokio::task::spawn_blocking(move || changes(&path, &remote, applied.as_ref()))
                .await
                .map_err(git_error)??
        };
        let Some((lock, mut changes)) = opened else {
            return Ok(None);
        };
        let (sender, batches) = mpsc::channel(BUFFERED_BATCHES);
        let revision = changes.target().as_str().to_owned();
        let instance = changes.manifest().instance.clone();
        let complete = changes.base().is_none();
        let reader = tokio::task::spawn_blocking(move || {
            let read = read(&mut changes, sender);
            (read, CacheLock { path, _file: lock })
        });
        Ok(Some(Update {
            revision,
            instance,
            complete,
            batches,
            reader: Some(reader),
        }))
    }

    pub(super) async fn discard(&self, id: &str) {
        let Ok(path) = self.path(id) else {
            return;
        };
        let removal = tokio::task::spawn_blocking(move || remove(&path))
            .await
            .map_err(git_error)
            .flatten();
        if let Err(error) = removal {
            tracing::warn!(source = id, %error, "Mapping cache cleanup deferred");
        }
    }

    fn path(&self, id: &str) -> Result<PathBuf, ApplicationError> {
        Uuid::parse_str(id).map_err(|_| invalid_request("Invalid mapping source ID"))?;
        Ok(self.directory.join(id))
    }
}

fn changes(
    path: &Path,
    remote: &RemoteBranch,
    applied: Option<&Commit>,
) -> Result<Option<(fs::File, Changes)>, ApplicationError> {
    let lock = lock(path)?;
    let git = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => GitRepository::open(path).map_err(git_error)?,
        Ok(_) => return Err(invalid_request("Mapping cache is not a directory")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => initialize(path)?,
        Err(error) => return Err(git_error(error)),
    };
    let target = if applied.is_some() {
        git.fetch_branch(remote)
    } else {
        git.fetch_snapshot(remote)
    }
    .map_err(|error| match error {
        Error::Fetch { .. } => ApplicationError::internal(
            "Could not fetch this branch. Check that it exists and can be read without signing in.",
        ),
        other => git_error(other),
    })?;
    if applied == Some(&target) {
        return Ok(None);
    }
    if let Some(base) = applied
        && !matches!(git.is_ancestor(base, &target), Ok(true))
    {
        return Err(invalid_request(
            "Cannot verify continuity with the installed mapping revision. Review the new history, then explicitly remove and re-add the source to reset it.",
        ));
    }
    let changes = Changes::between(git, applied, &target).map_err(git_error)?;
    Ok(Some((lock, changes)))
}

fn read(changes: &mut Changes, sender: mpsc::Sender<Batch>) -> Result<(), ApplicationError> {
    while let Some(shards) = changes.next_batch().map_err(git_error)? {
        if sender.blocking_send(Batch::from(shards)).is_err() {
            break;
        }
    }
    Ok(())
}

fn initialize(path: &Path) -> Result<GitRepository, ApplicationError> {
    let parent = path.parent().expect("cache paths have a parent");
    let staging = tempfile::tempdir_in(parent).map_err(git_error)?;
    let temporary = staging.path().join("repository");
    GitRepository::init_cache(&temporary).map_err(git_error)?;
    fs::rename(&temporary, path).map_err(git_error)?;
    GitRepository::open(path).map_err(git_error)
}

fn remove(path: &Path) -> Result<(), ApplicationError> {
    let lock = open_lock(path)?;
    lock.lock().map_err(git_error)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path).map_err(git_error)?,
        Ok(_) => return Err(invalid_request("Mapping cache is not a directory")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(git_error(error)),
    }
    fs::remove_file(path.with_extension("lock")).map_err(git_error)
}

fn collect_garbage(path: &Path) {
    let mut command = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    let status = command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("--git-dir")
        .arg(path)
        .args(["-c", "gc.autoDetach=false", "gc", "--auto", "--quiet"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !status.is_ok_and(|status| status.success()) {
        tracing::warn!(cache = %path.display(), "Mapping cache garbage collection failed");
    }
}

fn lock(path: &Path) -> Result<fs::File, ApplicationError> {
    let lock = open_lock(path)?;
    lock.try_lock().map_err(git_error)?;
    Ok(lock)
}

fn open_lock(path: &Path) -> Result<fs::File, ApplicationError> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32);
    }
    options.open(path.with_extension("lock")).map_err(git_error)
}

fn git_error(error: impl std::fmt::Display) -> ApplicationError {
    ApplicationError::internal(format!("Mapping Git repository failed: {error}"))
}
