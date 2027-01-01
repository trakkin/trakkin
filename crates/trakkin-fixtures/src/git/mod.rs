mod http;

pub use http::GitService;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs, iter,
    path::{Path, PathBuf},
    time::Duration,
};

use tokio::{
    net::TcpListener,
    process::Command,
    task::{JoinHandle, spawn_blocking},
    time::timeout,
};
use trakkin_mappings_corpus::{Corpus, Edit, GitRepository, Patch, PatchLimits};
use trakkin_mappings_language::{Record, parse};

use crate::corpus::git_command;

pub struct GitServer {
    pub source: PathBuf,
    pub remote: String,
    pub service: GitService,
    task: JoinHandle<()>,
}

impl GitServer {
    pub async fn open(root: &Path) -> Self {
        let source = root.join("community");
        let output = Command::from(git_command())
            .args([
                "init",
                "--bare",
                "--initial-branch=main",
                "--object-format=sha1",
                "--template=",
            ])
            .arg(&source)
            .output()
            .await
            .unwrap();
        assert!(output.status.success());
        for (name, value) in [
            ("user.name", "Fixture"),
            ("user.email", "fixture@localhost"),
            ("commit.gpgsign", "false"),
        ] {
            let output = Command::from(git_command())
                .arg("--git-dir")
                .arg(&source)
                .args(["config", name, value])
                .output()
                .await
                .unwrap();
            assert!(output.status.success());
        }
        Self::serve(root, source).await
    }

    pub async fn serve(root: &Path, source: PathBuf) -> Self {
        let service = GitService::new(root.to_owned());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let remote = format!("http://{}/community", listener.local_addr().unwrap());
        let router = service.router("/community/{*path}");
        let task = tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        Self {
            source,
            remote,
            service,
            task,
        }
    }

    pub async fn commit(&self, accepted: &str) -> String {
        self.commit_records(parse(accepted).unwrap().into_records())
            .await
    }

    pub async fn commit_records(&self, records: impl IntoIterator<Item = Record>) -> String {
        let records = records.into_iter().collect::<Vec<_>>();
        let namespaces = iter::once("fixture".into())
            .chain(records.iter().flat_map(|record| {
                record
                    .statement()
                    .selections()
                    .map(|selection| selection.root.namespace().to_owned())
                    .collect::<Vec<_>>()
            }))
            .collect::<BTreeSet<_>>();
        let manifest = manifest(&namespaces);
        if self.read("HEAD:manifest.toml").await.as_deref() != Some(manifest.as_str()) {
            self.commit_files(BTreeMap::from([("manifest.toml".into(), manifest)]))
                .await;
        }
        let source = self.source.clone();
        spawn_blocking(move || publish(&source, records))
            .await
            .unwrap();
        self.read("refs/heads/main").await.unwrap()
    }

    async fn read(&self, object: &str) -> Option<String> {
        let arguments = if object.contains(':') {
            ["show", object]
        } else {
            ["rev-parse", object]
        };
        let output = Command::from(git_command())
            .arg("--git-dir")
            .arg(&self.source)
            .args(arguments)
            .output()
            .await
            .unwrap();
        output.status.success().then(|| {
            let text = String::from_utf8(output.stdout).unwrap();
            if object.contains(':') {
                text
            } else {
                text.trim().to_owned()
            }
        })
    }

    pub async fn commit_files(&self, files: BTreeMap<String, String>) -> String {
        let checkout = tempfile::tempdir().unwrap();
        for (path, bytes) in files {
            let path = checkout.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        let mut revision = String::new();
        for arguments in [
            vec!["add", "--all"],
            vec!["commit", "--allow-empty", "-m", "Publish fixture"],
            vec!["rev-parse", "HEAD"],
        ] {
            let output = Command::from(git_command())
                .current_dir(checkout.path())
                .arg("--git-dir")
                .arg(&self.source)
                .arg("--work-tree")
                .arg(checkout.path())
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@localhost",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(arguments)
                .output()
                .await
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            revision = String::from_utf8(output.stdout).unwrap().trim().to_owned();
        }
        revision
    }

    /// Moves the branch back to an earlier commit.
    pub async fn rewind(&self, commit: &str) {
        let output = Command::from(git_command())
            .arg("--git-dir")
            .arg(&self.source)
            .args(["update-ref", "refs/heads/main", commit])
            .output()
            .await
            .unwrap();
        assert!(output.status.success());
    }

    pub async fn wait_for_fetch(&self) {
        timeout(Duration::from_secs(10), self.service.requested.notified())
            .await
            .unwrap();
    }
}

impl Drop for GitServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub fn assertion_id(text: &str) -> String {
    format!(
        "v1:{}",
        parse(text).unwrap().records()[0].assertion_id().hex()
    )
}

fn manifest(namespaces: &BTreeSet<String>) -> String {
    let mut manifest =
        String::from("version = 1\ninstance = \"fixture\"\nlicenses = [\"CC0-1.0\"]\n");
    for namespace in namespaces {
        manifest.push_str(&format!(
            "\n[namespaces.\"{namespace}\"]\ndescription = \"Fixture references\"\n"
        ));
    }
    manifest
}

fn publish(source: &Path, records: Vec<Record>) {
    let mut corpus = Corpus::local(
        GitRepository::open(source).unwrap(),
        "refs/heads/main",
        "fixture",
    )
    .unwrap();
    let snapshot = corpus.refresh().unwrap();
    let wanted = records
        .iter()
        .map(|record| record.assertion_id())
        .collect::<BTreeSet<_>>();
    let removed = snapshot
        .assertions(None, usize::MAX)
        .filter(|(id, _)| !wanted.contains(*id))
        .map(|(id, existing)| Edit::Remove {
            id: id.clone(),
            expected: existing.record.revision().clone(),
        })
        .collect::<Vec<_>>();
    let changed = records.iter().filter_map(|record| {
        let text = record.format();
        match snapshot.get(&record.assertion_id()) {
            None => Some(Edit::Add { text }),
            Some(existing) if existing.record.revision() != record.revision() => {
                Some(Edit::Replace {
                    id: record.assertion_id(),
                    expected: existing.record.revision().clone(),
                    text,
                })
            }
            Some(_) => None,
        }
    });
    let patch = Patch {
        edits: removed.into_iter().chain(changed).collect(),
    };
    let limits = PatchLimits {
        edits: usize::MAX,
        bytes: usize::MAX,
    };
    corpus
        .commit_local(&snapshot, &patch, limits, "Publish fixture")
        .unwrap();
}
