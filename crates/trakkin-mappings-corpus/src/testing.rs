use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use tempfile::TempDir;

use crate::{Commit, GitRepository};

pub const MANIFEST: &str = r#"
version = 1
instance = "example"
licenses = ["CC0-1.0"]
[namespaces]
a = {}
b = {}
"#;

pub struct Repository {
    directory: TempDir,
    pub git: GitRepository,
}

impl Repository {
    pub fn init() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        git(root, &["init", "--object-format=sha1", "-b", "main"]);
        git(root, &["config", "user.name", "Mappings Test"]);
        git(root, &["config", "user.email", "test@example.invalid"]);
        let git = GitRepository::open(root).unwrap();
        Self { directory, git }
    }

    pub fn example() -> Self {
        let repository = Self::init();
        repository.write("manifest.toml", MANIFEST);
        repository
    }

    pub fn root(&self) -> &Path {
        self.directory.path()
    }

    pub fn path(&self, file: &str) -> PathBuf {
        self.root().join(file)
    }

    pub fn run(&self, args: &[&str]) -> String {
        git(self.root(), args)
    }

    pub fn write(&self, file: &str, bytes: impl AsRef<[u8]>) {
        let path = self.path(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    pub fn commit(&self) -> Commit {
        self.commit_with_env(&[])
    }

    pub fn commit_at(&self, date: &str) -> Commit {
        self.commit_with_env(&[("GIT_AUTHOR_DATE", date), ("GIT_COMMITTER_DATE", date)])
    }

    fn commit_with_env(&self, env: &[(&str, &str)]) -> Commit {
        self.run(&["add", "--all"]);
        git_with_env(self.root(), &["commit", "-m", "fixture"], env);
        self.run(&["rev-parse", "HEAD"]).trim().parse().unwrap()
    }
}

pub fn git(path: &Path, args: &[&str]) -> String {
    git_with_env(path, args, &[])
}

fn git_with_env(path: &Path, args: &[&str], env: &[(&str, &str)]) -> String {
    let out = Command::new("git")
        .envs(env.iter().copied())
        .current_dir(path)
        .args([
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "user.name=Mappings Test",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
