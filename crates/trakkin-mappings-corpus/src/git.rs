use std::{
    fmt, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    str::FromStr,
    time::Duration,
};

use fs2::FileExt;
use wait_timeout::ChildExt;

use crate::{Error, Result, layout::check_path, location::short_branch};

const MAX_LIST: usize = 256 * 1024 * 1024;
const MAX_DIFF: usize = 16 * 1024 * 1024;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
const FETCH_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct Commit(String);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GitTransport {
    HttpsOnly,
    HttpsOrLoopbackHttp,
}

#[derive(Clone, Debug)]
pub struct RemoteBranch {
    url: url::Url,
    branch_ref: String,
}

#[derive(Clone, Debug)]
pub struct GitRepository {
    path: PathBuf,
}

#[derive(Debug)]
pub(crate) struct Blob {
    pub(crate) oid: String,
    pub(crate) size: usize,
}

struct Identity {
    name: String,
    email: String,
}

impl Commit {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Commit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for Commit {
    type Error = Error;

    fn try_from(value: String) -> Result<Self> {
        value.parse()
    }
}

impl FromStr for Commit {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        if valid_oid(value) {
            Ok(Self(value.to_owned()))
        } else {
            Err(Error::Git("expected full object ID".into()))
        }
    }
}

fn valid_oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl RemoteBranch {
    pub fn new(url: &str, branch_ref: &str, transport: GitTransport) -> Result<Self> {
        check_branch(branch_ref)?;
        if branch_ref.len() > "refs/heads/".len() + 128 {
            return Err(Error::Git("remote branch name exceeds 128 bytes".into()));
        }
        let invalid = || {
            Error::Git("remote must be an explicit HTTPS URL or permitted loopback HTTP URL, without credentials, query or fragment".into())
        };
        let remote = url::Url::parse(url).map_err(|_| invalid())?;
        let permitted = match remote.scheme() {
            "https" => url.starts_with("https://"),
            "http" if transport == GitTransport::HttpsOrLoopbackHttp => {
                url.starts_with("http://")
                    && match remote.host() {
                        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
                        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
                        _ => false,
                    }
            }
            _ => false,
        };
        if !permitted
            || url
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || c == '\\')
            || remote.host().is_none()
            || !remote.username().is_empty()
            || remote.password().is_some()
            || remote.query().is_some()
            || remote.fragment().is_some()
        {
            return Err(invalid());
        }
        Ok(Self {
            url: remote,
            branch_ref: branch_ref.into(),
        })
    }

    pub fn url(&self) -> &str {
        self.url.as_str()
    }

    pub fn branch_ref(&self) -> &str {
        &self.branch_ref
    }
}

impl GitRepository {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let repository = Self {
            path: fs::canonicalize(path)?,
        };
        repository.run(&["rev-parse", "--git-dir"], 4096)?;
        Ok(repository)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub fn cache(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if path.exists() {
            return Self::open(path);
        }
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        match Self::init_cache(path) {
            Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                Self::open(path)
            }
            result => result,
        }
    }

    pub fn init_cache(path: impl AsRef<Path>) -> Result<Self> {
        fs::create_dir(path.as_ref())?;
        let repository = Self {
            path: fs::canonicalize(path)?,
        };
        // Git 3.0 creates SHA-256 repositories by default, which cannot fetch from SHA-1 remotes.
        repository.run(
            &["init", "--bare", "--object-format=sha1", "--template="],
            4096,
        )?;
        Ok(repository)
    }

    pub fn fetch(&self, remote: &str, branch_ref: &str) -> Result<Commit> {
        self.fetch_branch(&RemoteBranch::new(
            remote,
            branch_ref,
            GitTransport::HttpsOnly,
        )?)
    }

    pub fn fetch_branch(&self, remote: &RemoteBranch) -> Result<Commit> {
        self.fetch_remote(remote, false)
    }

    pub fn fetch_snapshot(&self, remote: &RemoteBranch) -> Result<Commit> {
        self.fetch_remote(remote, true)
    }

    fn fetch_remote(&self, remote: &RemoteBranch, snapshot: bool) -> Result<Commit> {
        if self.run(&["rev-parse", "--is-bare-repository"], 64)? != b"true\n" {
            return Err(Error::Git("fetch requires a dedicated bare cache".into()));
        }
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.path.join("trakkin-fetch.lock"))?;
        FileExt::lock_exclusive(&lock)?;
        let destination = format!(
            "refs/trakkin/corpus/{}",
            trakkin_mappings_language::Digest::of_bytes(
                format!("{}\0{}", remote.url(), remote.branch_ref()).as_bytes()
            )
            .hex()
        );
        let refspec = format!("+{}:{destination}", remote.branch_ref());
        let fetch = |shallow| {
            let mut args = vec![
                "fetch",
                "--no-tags",
                "--no-recurse-submodules",
                "--no-write-fetch-head",
                "--no-auto-maintenance",
            ];
            if shallow {
                args.push("--depth=1");
            }
            args.extend(["--", remote.url(), &refspec]);
            self.command_configured(&args, 4096, &[], remote.url.scheme(), None, FETCH_TIMEOUT)
        };
        let (mut status, _) = fetch(snapshot)?;
        if snapshot && !status.success() {
            // Static HTTP repositories do not support shallow fetches.
            (status, _) = fetch(false)?;
        }
        if !status.success() {
            return Err(Error::Fetch {
                branch: short_branch(remote.branch_ref()).to_owned(),
                status,
            });
        }
        self.resolve(&destination)
    }

    pub fn head(&self, branch_ref: &str) -> Result<Commit> {
        check_branch(branch_ref)?;
        self.resolve(branch_ref)
    }

    pub(crate) fn tree_id(&self, commit: &Commit) -> Result<String> {
        let object = format!("{commit}^{{tree}}");
        let bytes = self.run(&["rev-parse", "--verify", "--end-of-options", &object], 256)?;
        let oid = utf8(&bytes)?.trim_end();
        if !valid_oid(oid) {
            return Err(Error::Git("expected a full tree object ID".into()));
        }
        Ok(oid.into())
    }

    fn resolve(&self, reference: &str) -> Result<Commit> {
        let object = format!("{reference}^{{commit}}");
        let bytes = self.run(&["rev-parse", "--verify", "--end-of-options", &object], 256)?;
        utf8(&bytes)?.trim_end().parse()
    }

    fn verify_commit(&self, commit: &Commit) -> Result<()> {
        if self.resolve(commit.as_str())? != *commit {
            return Err(Error::Git("revision is not an exact commit object".into()));
        }
        Ok(())
    }

    pub(crate) fn retain_rebuild(&self, target: &Commit, retain: bool) -> Result<()> {
        let reference = format!("refs/trakkin/rebuild/{}", target.as_str());
        if retain {
            self.verify_commit(target)?;
            self.run(&["update-ref", &reference, target.as_str()], 1024)?;
        } else {
            self.run(&["update-ref", "-d", &reference], 1024)?;
        }
        Ok(())
    }

    pub(crate) fn contains(&self, commit: &Commit) -> Result<bool> {
        let object = format!("{}^{{commit}}", commit.as_str());
        let (status, _) = self.command(&["cat-file", "-e", &object], 0, &[])?;
        Ok(status.success())
    }

    pub fn is_ancestor(&self, base: &Commit, next: &Commit) -> Result<bool> {
        self.verify_commit(base)?;
        self.verify_commit(next)?;
        let (status, _) = self.command(
            &["merge-base", "--is-ancestor", base.as_str(), next.as_str()],
            0,
            &[],
        )?;
        match status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(Error::Git("merge-base failed".into())),
        }
    }

    pub(crate) fn tree(&self, commit: &Commit, paths: &[String]) -> Result<Vec<(String, Blob)>> {
        self.verify_commit(commit)?;
        let mut args = vec![
            "ls-tree",
            "-r",
            "-z",
            "-l",
            "--full-tree",
            commit.as_str(),
            "--",
        ];
        args.extend(paths.iter().map(String::as_str));
        let bytes = self.run(&args, MAX_LIST)?;
        nul(&bytes)
            .map(|item| {
                let (info, path) = utf8(item)?
                    .split_once('\t')
                    .ok_or_else(|| Error::Git("malformed tree entry".into()))?;
                check_path(path)?;
                let fields: Vec<_> = info.split_whitespace().collect();
                let [mode, "blob", oid, size] = fields.as_slice() else {
                    return Err(Error::Invalid(format!("nonregular Git entry: {path}")));
                };
                if !matches!(*mode, "100644" | "100755") || !valid_oid(oid) {
                    return Err(Error::Invalid(format!("nonregular Git entry: {path}")));
                }
                let size = size
                    .parse()
                    .map_err(|_| Error::Git("malformed blob size".into()))?;
                Ok((
                    path.to_owned(),
                    Blob {
                        oid: (*oid).to_owned(),
                        size,
                    },
                ))
            })
            .collect()
    }

    pub(crate) fn changes(&self, base: &Commit, next: &Commit) -> Result<Vec<String>> {
        self.verify_commit(base)?;
        self.verify_commit(next)?;
        let bytes = self.run(
            &[
                "diff-tree",
                "--no-renames",
                "--no-commit-id",
                "--name-only",
                "-r",
                "-z",
                base.as_str(),
                next.as_str(),
                "--",
            ],
            MAX_DIFF,
        )?;
        nul(&bytes)
            .map(|path| {
                let path = utf8(path)?;
                check_path(path)?;
                Ok(path.to_owned())
            })
            .collect()
    }

    pub(crate) fn read(&self, blobs: &[&Blob]) -> Result<Vec<Vec<u8>>> {
        if blobs.is_empty() {
            return Ok(Vec::new());
        }
        let input: String = blobs.iter().map(|blob| format!("{}\n", blob.oid)).collect();
        let cap = blobs
            .iter()
            .try_fold(0usize, |sum, blob| sum.checked_add(blob.size + 128))
            .ok_or(Error::Limit("blob batch bytes"))?;
        let bytes = self.run_with_index(&["cat-file", "--batch"], cap, input.as_bytes(), None)?;
        let mut rest = bytes.as_slice();
        blobs
            .iter()
            .map(|blob| {
                let (header, body) = rest.split_at(
                    rest.iter()
                        .position(|b| *b == b'\n')
                        .ok_or_else(|| Error::Git("incomplete cat-file header".into()))?,
                );
                if utf8(header)? != format!("{} blob {}", blob.oid, blob.size)
                    || body.get(blob.size + 1) != Some(&b'\n')
                {
                    return Err(Error::Git("unexpected cat-file response".into()));
                }
                rest = &body[blob.size + 2..];
                Ok(body[1..blob.size + 1].to_vec())
            })
            .collect()
    }

    pub(crate) fn prepare_local(
        &self,
        branch: &str,
        base: &Commit,
        files: &[crate::FileChange],
        message: &str,
    ) -> Result<Option<Commit>> {
        check_branch(branch)?;
        if &self.head(branch)? != base {
            return Err(Error::Conflict("the local branch moved".into()));
        }
        if files.is_empty() {
            return Ok(None);
        }
        let identity = self.identity()?;
        let directory = tempfile::tempdir()?;
        let index = directory.path().join("index");
        let run =
            |args: &[&str], cap, input: &[u8]| self.run_with_index(args, cap, input, Some(&index));
        run(&["read-tree", base.as_str()], 2048, &[])?;
        let mut paths = Vec::new();
        for (i, file) in files.iter().enumerate() {
            check_path(&file.path)?;
            if let Some(bytes) = &file.content {
                let blob = directory.path().join(i.to_string());
                let name = blob
                    .to_str()
                    .filter(|s| !s.contains(['\n', '\r']))
                    .ok_or_else(|| Error::Git("invalid temporary Git object path".into()))?;
                fs::write(&blob, bytes)?;
                writeln!(paths, "{name}")?;
            }
        }
        let hashes = if paths.is_empty() {
            Vec::new()
        } else {
            let cap = files
                .len()
                .checked_mul(66)
                .ok_or(Error::Limit("Git object list"))?;
            run(
                &["hash-object", "-w", "--no-filters", "--stdin-paths"],
                cap,
                &paths,
            )?
        };
        let mut hashes = utf8(&hashes)?.lines();
        let mut entries = Vec::new();
        let zero = "0".repeat(base.as_str().len());
        for file in files {
            if file.content.is_some() {
                let oid = hashes
                    .next()
                    .filter(|oid| valid_oid(oid))
                    .ok_or_else(|| Error::Git("missing written blob".into()))?;
                write!(entries, "100644 {oid}\t{}\0", file.path)?;
            } else {
                write!(entries, "0 {zero}\t{}\0", file.path)?;
            }
        }
        if hashes.next().is_some() {
            return Err(Error::Git("unexpected written blob".into()));
        }
        run(&["update-index", "-z", "--index-info"], 2048, &entries)?;
        let tree = run(&["write-tree"], 2048, &[])?;
        let tree = utf8(&tree)?.trim_end();
        let commit = run(
            &identity.args(&["commit-tree", tree, "-p", base.as_str(), "-F", "-"]),
            2048,
            message.as_bytes(),
        )?;
        let commit: Commit = utf8(&commit)?.trim_end().parse()?;
        Ok(Some(commit))
    }

    pub(crate) fn advance(&self, branch: &str, base: &Commit, commit: &Commit) -> Result<()> {
        if self.head(branch)? != *base {
            return Err(Error::Conflict("the local branch moved".into()));
        }
        let identity = self.identity()?;
        if let Some(worktree) = self.worktree_of(branch)? {
            let checkout = Self { path: worktree };
            let (status, _) = checkout.command(
                &identity.args(&["merge", "--ff-only", "--quiet", commit.as_str()]),
                4096,
                &[],
            )?;
            if !status.success() {
                return Err(Error::Conflict(format!(
                    "could not fast-forward {}; commit or stash local changes to assertions first",
                    checkout.path.display()
                )));
            }
            return Ok(());
        }
        let (status, _) = self.command(
            &[
                "update-ref",
                "--no-deref",
                branch,
                commit.as_str(),
                base.as_str(),
            ],
            1024,
            &[],
        )?;
        if !status.success() {
            return Err(Error::Conflict(
                "could not advance the local branch from the planned head".into(),
            ));
        }
        Ok(())
    }

    fn worktree_of(&self, branch: &str) -> Result<Option<PathBuf>> {
        let listing = self.run(&["worktree", "list", "--porcelain", "-z"], 1024 * 1024)?;
        let checked_out = format!("branch {branch}");
        let mut current = None;
        for field in nul(&listing) {
            let field = utf8(field)?;
            if let Some(path) = field.strip_prefix("worktree ") {
                current = Some(PathBuf::from(path));
            } else if field == checked_out {
                return Ok(current);
            }
        }
        Ok(None)
    }

    fn identity(&self) -> Result<Identity> {
        let unknown = || Error::Git("set user.name and user.email in Git to record commits".into());
        let output = Command::new("git")
            .current_dir(&self.path)
            .args(["var", "GIT_COMMITTER_IDENT"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        if !output.status.success() {
            return Err(unknown());
        }
        let ident = String::from_utf8(output.stdout).map_err(|_| unknown())?;
        let (name, rest) = ident.split_once(" <").ok_or_else(unknown)?;
        let (email, _) = rest.split_once('>').ok_or_else(unknown)?;
        if [name, email]
            .iter()
            .any(|part| part.trim().is_empty() || part.chars().any(char::is_control))
        {
            return Err(unknown());
        }
        Ok(Identity {
            name: format!("user.name={name}"),
            email: format!("user.email={email}"),
        })
    }

    fn run(&self, args: &[&str], cap: usize) -> Result<Vec<u8>> {
        self.run_with_index(args, cap, &[], None)
    }

    fn run_with_index(
        &self,
        args: &[&str],
        cap: usize,
        input: &[u8],
        index: Option<&Path>,
    ) -> Result<Vec<u8>> {
        let (status, bytes) =
            self.command_configured(args, cap, input, "https", index, COMMAND_TIMEOUT)?;
        if !status.success() {
            let command = subcommand(args);
            return Err(Error::Git(format!("{command} failed ({status})")));
        }
        Ok(bytes)
    }

    fn command(&self, args: &[&str], cap: usize, input: &[u8]) -> Result<(ExitStatus, Vec<u8>)> {
        self.command_configured(args, cap, input, "https", None, COMMAND_TIMEOUT)
    }

    fn command_configured(
        &self,
        args: &[&str],
        cap: usize,
        input: &[u8],
        protocol: &str,
        index: Option<&Path>,
        timeout: Duration,
    ) -> Result<(ExitStatus, Vec<u8>)> {
        let mut command = Command::new("git");
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        for (key, _) in std::env::vars_os() {
            let name = key.to_string_lossy();
            if name.starts_with("GIT_")
                || (protocol == "http" && name.to_ascii_lowercase().ends_with("_proxy"))
            {
                command.env_remove(key);
            }
        }
        if let Some(index) = index {
            command.env("GIT_INDEX_FILE", index);
        }
        if protocol == "http" {
            command.args(["-c", "http.followRedirects=false", "-c", "http.proxy="]);
        }
        let mut child = command
            .current_dir(&self.path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", protocol)
            .args([
                "--no-replace-objects",
                "--literal-pathspecs",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "fetch.fsckObjects=true",
                "-c",
                "credential.helper=",
                "-c",
                "http.lowSpeedLimit=1",
                "-c",
                "http.lowSpeedTime=30",
            ])
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let pipe = child.stdout.take().expect("piped stdout");
        let mut stdin = child.stdin.take().expect("piped stdin");
        std::thread::scope(|scope| {
            let reader = scope.spawn(move || {
                let mut bytes = Vec::new();
                pipe.take(cap as u64 + 1).read_to_end(&mut bytes)?;
                Ok::<_, std::io::Error>(bytes)
            });
            let writer = scope.spawn(move || stdin.write_all(input));
            let status = child.wait_timeout(timeout);
            if !matches!(status, Ok(Some(_))) {
                #[cfg(unix)]
                if let Ok(group) = i32::try_from(child.id()) {
                    #[allow(unsafe_code)]
                    unsafe {
                        libc::killpg(group, libc::SIGKILL)
                    };
                }
                let _ = child.kill();
                child.wait()?;
            }
            let status = status?;
            let bytes = reader.join().expect("read thread")?;
            if bytes.len() > cap {
                return Err(Error::Limit("Git output bytes"));
            }
            let status = status.ok_or(Error::Limit("Git command duration"))?;
            if status.success() {
                writer.join().expect("input thread")?;
            }
            Ok((status, bytes))
        })
    }
}

impl Identity {
    fn args<'a>(&'a self, command: &[&'a str]) -> Vec<&'a str> {
        let mut args = vec!["-c", &self.name, "-c", &self.email, "-c", "gc.auto=0"];
        args.extend_from_slice(command);
        args
    }
}

fn subcommand<'a>(args: &[&'a str]) -> &'a str {
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        if arg != "-c" {
            return arg;
        }
        args.next();
    }
    "git"
}

pub(crate) fn check_branch(reference: &str) -> Result<()> {
    if reference
        .strip_prefix("refs/heads/")
        .is_none_or(str::is_empty)
        || reference.contains("..")
        || reference
            .split('/')
            .any(|p| p.is_empty() || p.starts_with('.') || p.ends_with('.') || p.ends_with(".lock"))
        || !reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
    {
        return Err(Error::Git(
            "configure an explicit refs/heads/ branch".into(),
        ));
    }
    Ok(())
}

fn utf8(bytes: &[u8]) -> Result<&str> {
    std::str::from_utf8(bytes).map_err(|_| Error::Git("non-UTF-8 tree metadata".into()))
}

fn nul(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_branch_requires_an_explicit_transport_and_ref() {
        let branch = "refs/heads/main";
        let dev = GitTransport::HttpsOrLoopbackHttp;
        for url in [
            "file:///tmp/repository",
            "http://localhost/repo",
            "http://192.0.2.1/repo",
            "https://user:pass@example.invalid/repo",
            "https://example.invalid/repo?branch=main",
            "https://example.invalid/repo#ref",
        ] {
            assert!(
                RemoteBranch::new(url, branch, dev).is_err(),
                "accepted {url}"
            );
        }
        assert!(RemoteBranch::new("http://[::1]/repo", branch, dev).is_ok());
        assert!(RemoteBranch::new("http://[::1]/repo", branch, GitTransport::HttpsOnly).is_err());
        assert!(RemoteBranch::new("https://example.invalid/repo", "main", dev).is_err());
    }
}
