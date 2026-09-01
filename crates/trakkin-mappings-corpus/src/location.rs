use std::{
    ffi::OsString,
    fmt,
    path::{Path, PathBuf},
};

use crate::{Corpus, Error, GitRepository, GitTransport, RemoteBranch, Result, git::check_branch};

const CACHE_VARIABLE: &str = "TRAKKIN_MAPPINGS_CORPUS_CACHE";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Location {
    repository: String,
    branch: String,
}

impl Location {
    pub fn new(repository: &str, branch: &str) -> Result<Self> {
        if branch.starts_with("refs/") {
            return Err(Error::Git("use a short branch name such as `main`".into()));
        }
        let branch_ref = branch_ref(branch);
        check_branch(&branch_ref)?;
        let repository = if is_url(repository) {
            RemoteBranch::new(repository, &branch_ref, GitTransport::HttpsOnly)?
                .url()
                .to_owned()
        } else {
            std::fs::canonicalize(repository)?
                .into_os_string()
                .into_string()
                .map_err(|_| Error::Git("local corpus paths must be UTF-8".into()))?
        };
        Ok(Self {
            repository,
            branch: branch.into(),
        })
    }

    pub fn recorded(repository: String, branch: String) -> Self {
        Self { repository, branch }
    }

    pub(crate) fn local(path: &Path, branch_ref: &str) -> Self {
        Self {
            repository: path.to_string_lossy().into_owned(),
            branch: short_branch(branch_ref).into(),
        }
    }

    pub fn repository(&self) -> &str {
        &self.repository
    }

    pub fn branch(&self) -> &str {
        &self.branch
    }

    pub fn is_remote(&self) -> bool {
        is_url(&self.repository)
    }

    pub fn open(
        &self,
        instance: Option<&str>,
        cache: impl FnOnce() -> Result<PathBuf>,
    ) -> Result<Corpus> {
        let branch_ref = branch_ref(&self.branch);
        if self.is_remote() {
            let remote = RemoteBranch::new(&self.repository, &branch_ref, GitTransport::HttpsOnly)?;
            return Corpus::tracking(GitRepository::cache(cache()?)?, remote, instance);
        }
        let git = GitRepository::open(&self.repository)?;
        match instance {
            Some(instance) => Corpus::local(git, &branch_ref, instance),
            None => Corpus::local_inferred(git, &branch_ref),
        }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} (branch {})", self.repository, self.branch)
    }
}

fn is_url(repository: &str) -> bool {
    repository.contains("://")
}

fn branch_ref(branch: &str) -> String {
    format!("refs/heads/{branch}")
}

pub(crate) fn short_branch(branch_ref: &str) -> &str {
    branch_ref.strip_prefix("refs/heads/").unwrap_or(branch_ref)
}

pub fn cache_directory() -> Result<PathBuf> {
    resolve_cache(|name| std::env::var_os(name))
}

fn resolve_cache(var: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf> {
    if let Some(path) = var(CACHE_VARIABLE).filter(|path| !path.is_empty()) {
        return Ok(path.into());
    }
    let absolute = |name| {
        var(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    absolute("XDG_CACHE_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".cache")))
        .map(|base| base.join("trakkin-mappings").join("corpus"))
        .ok_or_else(|| Error::Config(format!("{CACHE_VARIABLE} is required when HOME is not set")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_defaults_to_the_xdg_cache_directory() {
        let resolve = |vars: &[(&str, &str)]| {
            resolve_cache(|name| {
                vars.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| value.into())
            })
            .ok()
        };
        assert_eq!(
            resolve(&[(CACHE_VARIABLE, "/srv/corpus"), ("HOME", "/home/user")]),
            Some("/srv/corpus".into())
        );
        assert_eq!(
            resolve(&[("XDG_CACHE_HOME", "/var/cache"), ("HOME", "/home/user")]),
            Some("/var/cache/trakkin-mappings/corpus".into())
        );
        assert_eq!(
            resolve(&[("XDG_CACHE_HOME", "relative"), ("HOME", "/home/user")]),
            Some("/home/user/.cache/trakkin-mappings/corpus".into())
        );
        assert_eq!(resolve(&[]), None);
    }

    #[test]
    fn normalizes_repositories_and_validates_branches() {
        let url = Location::new("https://Example.invalid/owner/repo.git", "main").unwrap();
        assert_eq!(url.repository(), "https://example.invalid/owner/repo.git");
        assert!(url.is_remote());
        assert!(Location::new("http://example.invalid/repo", "main").is_err());
        assert!(Location::new("https://example.invalid/repo", "refs/heads/main").is_err());
        assert!(Location::new("https://example.invalid/repo", "../mappings").is_err());

        let directory = tempfile::tempdir().unwrap();
        let spelled = directory.path().join(".").join("");
        let local = Location::new(spelled.to_str().unwrap(), "main").unwrap();
        assert_eq!(
            Path::new(local.repository()),
            std::fs::canonicalize(directory.path()).unwrap()
        );
        assert!(!local.is_remote());
    }
}
