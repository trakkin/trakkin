use std::{
    fmt, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    str::FromStr,
};

use crate::{Error, Result, layout::check_path};

#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct Commit(String);

#[derive(Clone, Debug)]
pub struct GitRepository {
    path: PathBuf,
}

#[derive(Debug)]
pub(crate) struct Blob {
    pub(crate) oid: String,
    pub(crate) size: usize,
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

impl GitRepository {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let repository = Self {
            path: fs::canonicalize(path)?,
        };
        repository.run(&["rev-parse", "--git-dir"])?;
        Ok(repository)
    }

    pub fn head(&self, branch_ref: &str) -> Result<Commit> {
        check_branch(branch_ref)?;
        self.resolve(branch_ref)
    }

    fn resolve(&self, reference: &str) -> Result<Commit> {
        let object = format!("{reference}^{{commit}}");
        let bytes = self.run(&["rev-parse", "--verify", "--end-of-options", &object])?;
        utf8(&bytes)?.trim_end().parse()
    }

    fn verify_commit(&self, commit: &Commit) -> Result<()> {
        if self.resolve(commit.as_str())? != *commit {
            return Err(Error::Git("revision is not an exact commit object".into()));
        }
        Ok(())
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
        let bytes = self.run(&args)?;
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

    pub(crate) fn read(&self, blobs: &[&Blob]) -> Result<Vec<Vec<u8>>> {
        if blobs.is_empty() {
            return Ok(Vec::new());
        }
        let input: String = blobs.iter().map(|blob| format!("{}\n", blob.oid)).collect();
        let bytes = self.run_with_input(&["cat-file", "--batch"], input.as_bytes())?;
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

    fn run(&self, args: &[&str]) -> Result<Vec<u8>> {
        self.run_with_input(args, &[])
    }

    fn run_with_input(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        let mut child = Command::new("git")
            .current_dir(&self.path)
            .arg("--literal-pathspecs")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdin = child.stdin.take().expect("piped stdin");
        std::thread::scope(|scope| {
            let writer = scope.spawn(move || stdin.write_all(input));
            let output = child.wait_with_output()?;
            if !output.status.success() {
                return Err(Error::Git(format!(
                    "{} failed ({})",
                    args[0], output.status
                )));
            }
            writer.join().expect("input thread")?;
            Ok(output.stdout)
        })
    }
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
