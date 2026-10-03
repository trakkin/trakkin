use std::{
    collections::BTreeSet,
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::Arc,
    thread::{self, JoinHandle},
};

use trakkin_mappings_language::{Digest, parse};

use crate::{
    Changes, Commit, Corpus, Edit, Error, FileChange, GitRepository, GitTransport, Patch,
    PatchLimits, RemoteBranch, Snapshot,
    testing::{MANIFEST, Repository},
};

const A: &str = "a://1 <=> b://1\n";
const B: &str = "a://2 => b://2\n";
const SHARD: &str = "mappings/a+b/12/3.trk";
const MOVED: &str = "mappings/a+b/ab/c.trk";

struct DumbGitServer {
    address: std::net::SocketAddr,
    worker: Option<JoinHandle<()>>,
}

impl Repository {
    fn unrelated_commit(&self) -> Commit {
        let tree = self.run(&["mktree"]);
        self.run(&["commit-tree", tree.trim(), "-m", "unrelated"])
            .trim()
            .parse()
            .unwrap()
    }

    fn commit_and_refresh(&self, corpus: &mut Corpus) -> crate::Result<Arc<Snapshot>> {
        self.commit();
        corpus.refresh()
    }

    fn apply(&self, changes: Vec<FileChange>) {
        for FileChange { path, content } in changes {
            if let Some(bytes) = content {
                self.write(&path, bytes);
            } else if self.path(&path).exists() {
                fs::remove_file(self.path(&path)).unwrap();
            }
        }
    }
}

fn id(text: &str) -> Digest {
    parse(text).unwrap().records()[0].assertion_id()
}

fn shard(records: &[&str]) -> String {
    let mut records = records.to_vec();
    records.sort_unstable_by_key(|s| id(s));
    records.join("\n")
}

#[test]
fn delta_relocation_history_and_failed_refresh_are_atomic() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let first = repo.commit();
    assert_eq!(repo.git.head("refs/heads/main").unwrap(), first);
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let base = corpus.refresh().unwrap();
    let unrelated = repo.unrelated_commit();
    repo.run(&["update-ref", "refs/heads/main", unrelated.as_str()]);
    assert!(matches!(corpus.refresh(), Err(Error::Rebuild(_))));
    repo.run(&["update-ref", "refs/heads/main", first.as_str()]);
    assert_eq!(
        base.by_reference(&"b://1".parse().unwrap(), None, 10)
            .count(),
        1
    );

    fs::remove_file(repo.path(SHARD)).unwrap();
    repo.write(MOVED, shard(&[A, B]));
    let next = repo.commit();
    let indexed = corpus.refresh().unwrap();
    let rebuilt = Corpus::local(repo.git.clone(), "refs/heads/main", "example")
        .unwrap()
        .refresh()
        .unwrap();
    let list = |current: &Snapshot| {
        current
            .assertions(None, 10)
            .map(|(id, row)| (id.clone(), row.text, row.path))
            .collect::<Vec<_>>()
    };
    assert_eq!(list(&indexed), list(&rebuilt));
    assert_eq!(indexed.changed_since(&base).count(), 2);
    let referring = indexed
        .by_reference(&"b://1".parse().unwrap(), None, 10)
        .map(|(id, row)| (id.clone(), row.path))
        .collect::<Vec<_>>();
    assert_eq!(referring, [(id(A), MOVED.to_owned())]);
    assert_eq!(list(&corpus.resume(&first).unwrap()), list(&base));
    assert_eq!(list(&corpus.visible().unwrap()), list(&rebuilt));
    assert_eq!(base.get(&id(A)).unwrap().path, SHARD);
    assert_eq!(indexed.get(&id(A)).unwrap().path, MOVED);
    assert_eq!(
        corpus
            .historical(&first, SHARD, &id(A))
            .unwrap()
            .unwrap()
            .text,
        A
    );
    assert!(corpus.historical(&first, SHARD, &id(B)).unwrap().is_none());

    repo.write(SHARD, A);
    let duplicate = repo.commit();
    assert!(corpus.refresh().is_err());
    assert_eq!(&corpus.observed().unwrap().0, &duplicate);
    assert_eq!(corpus.visible().unwrap().commit(), &next);
    assert!(
        Corpus::local(repo.git, "refs/heads/main", "different")
            .unwrap()
            .refresh()
            .is_err()
    );
}

impl DumbGitServer {
    fn new(repository: PathBuf) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut input = BufReader::new(&mut stream);
                let mut line = String::new();
                if input.read_line(&mut line).unwrap() == 0 {
                    break;
                }
                let request = line.split_whitespace().nth(1).unwrap().to_owned();
                let path = request.trim_start_matches('/').split('?').next().unwrap();
                loop {
                    line.clear();
                    if input.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                        break;
                    }
                }
                assert!(!path.contains(".."));
                if path == "redirect/info/refs" {
                    write!(stream, "HTTP/1.1 302 Found\r\nLocation: /info/refs\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else if let Ok(body) = fs::read(repository.join(path)) {
                    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
                    stream.write_all(&body).unwrap();
                } else {
                    write!(
                        stream,
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                }
            }
        });
        Self {
            address,
            worker: Some(worker),
        }
    }
}

impl Drop for DumbGitServer {
    fn drop(&mut self) {
        drop(TcpStream::connect(self.address).unwrap());
        self.worker.take().unwrap().join().unwrap();
    }
}

#[test]
fn namespace_references_reject_nonconforming_selections() {
    let repo = Repository::example();
    repo.write(
        "manifest.toml",
        MANIFEST.replace(
            "a = {}",
            "a = { references = { '[0-9]+' = { part = ['part'] } } }",
        ),
    );
    repo.write(
        SHARD,
        shard(&[A, "a://2 :: part(part=1..) <=> b://2 :: part(part=1..)\n"]),
    );
    repo.commit();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let valid = corpus.refresh().unwrap();
    assert_eq!(valid.len(), 2);

    for (record, message) in [
        (
            "a://one <=> b://3\n",
            "a://one does not match any a reference pattern",
        ),
        (
            "a://3 :: episode(episode=1) <=> b://3 :: episode(episode=1)\n",
            "a://3 does not allow the selector episode(episode)",
        ),
    ] {
        repo.write(SHARD, shard(&[A, record]));
        assert!(matches!(
            repo.commit_and_refresh(&mut corpus),
            Err(Error::Language { diagnostic, .. }) if diagnostic.message == message
        ));
        assert_eq!(corpus.visible().unwrap().commit(), valid.commit());
    }
}

#[test]
fn remote_corpus_refreshes_incrementally_and_rejects_replaced_history_even_when_cold() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let first = repo.commit();
    repo.run(&["update-server-info"]);
    let server = DumbGitServer::new(repo.path(".git"));
    let url = format!("http://{}", server.address);
    let branch = "refs/heads/main";
    let transport = GitTransport::HttpsOrLoopbackHttp;
    let remote = RemoteBranch::new(&url, branch, transport).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let init = |name| GitRepository::init_cache(cache.path().join(name)).unwrap();
    let open = |git| Corpus::tracking(git, remote.clone(), None).unwrap();
    let git = init("cache");
    assert_eq!(git.fetch_snapshot(&remote).unwrap(), first);
    let mut corpus = open(git.clone());
    let base = corpus.refresh().unwrap();
    assert_eq!(base.commit(), &first);

    repo.write(MOVED, B);
    let next = repo.commit();
    repo.run(&["update-server-info"]);
    let hot = corpus.refresh().unwrap();
    let cold = open(init("fresh")).refresh().unwrap();
    assert_eq!(hot.commit(), &next);
    assert_eq!(cold.commit(), &next);
    assert_eq!(hot.changed_since(&base).collect::<Vec<_>>(), [&id(B)]);
    assert_eq!(hot.changed_since(&cold).count(), 0);

    repo.run(&["checkout", "--detach", first.as_str()]);
    repo.write(MOVED, shard(&[A, B]));
    fs::remove_file(repo.path(SHARD)).unwrap();
    let replacement = repo.commit();
    repo.run(&["update-ref", branch, replacement.as_str()]);
    repo.run(&["update-server-info"]);
    assert!(matches!(corpus.refresh(), Err(Error::Rebuild(_))));
    assert!(matches!(
        open(git.clone()).resume(&next),
        Err(Error::Rebuild(_))
    ));
    let mut empty = open(init("empty"));
    assert!(empty.resume(&next).is_err());
    assert_eq!(empty.refresh().unwrap().commit(), &replacement);
    assert_eq!(corpus.visible().unwrap().commit(), &next);

    let redirect = RemoteBranch::new(&format!("{url}/redirect"), branch, transport).unwrap();
    assert!(git.fetch_branch(&redirect).is_err());
}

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

#[test]
fn candidate_checks_the_combined_tree_and_invalid_modes() {
    let repo = Repository::example();
    repo.commit();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    corpus.refresh().unwrap();
    repo.write(SHARD, A);
    let accepted = repo.commit();
    corpus.refresh().unwrap();
    repo.write(MOVED, "# Independently reviewed\nb://1 !=> a://1\n");
    let rejected = repo.commit();
    assert!(
        matches!(corpus.candidate(&rejected), Err(Error::Invalid(message)) if message.contains("contradiction"))
    );
    assert_eq!(corpus.visible().unwrap().commit(), &accepted);

    fs::remove_file(repo.path(MOVED)).unwrap();
    repo.run(&[
        "update-index",
        "--add",
        "--cacheinfo",
        "160000",
        accepted.as_str(),
        "submodule",
    ]);
    repo.run(&["commit", "-m", "invalid submodule"]);

    assert!(corpus.refresh().is_err());
    assert_eq!(corpus.visible().unwrap().commit(), &accepted);
}

#[test]
fn patch_rebases_by_token_after_relocation_and_preserves_other_records() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    repo.commit();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let base = corpus.refresh().unwrap();
    let expected = base.get(&id(A)).unwrap().record.revision().clone();
    fs::remove_file(repo.path(SHARD)).unwrap();
    repo.write(MOVED, shard(&[A, B]));
    let current = repo.commit_and_refresh(&mut corpus).unwrap();

    let unchanged = Patch {
        edits: vec![Edit::Replace {
            id: id(A),
            expected: expected.clone(),
            text: A.into(),
        }],
    }
    .plan(&current)
    .unwrap();
    assert!(unchanged.files.is_empty() && unchanged.records.is_empty());

    let patch = Patch {
        edits: vec![Edit::Replace {
            id: id(A),
            expected,
            text: format!("# Reviewed provenance\n{A}"),
        }],
    };
    let plan = patch.plan(&current).unwrap();
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.files[0].path, MOVED);
    assert_eq!(plan.records.len(), 1);
    let change = &plan.records[0];
    assert_eq!(
        change.before.as_ref().unwrap().meaning,
        change.after.as_ref().unwrap().meaning
    );
    assert_ne!(
        change.before.as_ref().unwrap().token,
        change.after.as_ref().unwrap().token
    );
    repo.apply(plan.files);
    let updated = repo.commit_and_refresh(&mut corpus).unwrap();
    assert_eq!(updated.get(&id(B)).unwrap().text, B);
    assert_eq!(
        updated.get(&id(A)).unwrap().evaluated(),
        current.get(&id(A)).unwrap().evaluated()
    );
    assert!(matches!(patch.plan(&updated), Err(Error::Conflict(_))));
}

#[test]
fn bulk_write_follows_the_checkout_and_refuses_a_stale_base() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let head = repo.commit();
    repo.run(&["config", "user.name", "Corpus Test"]);
    repo.run(&["config", "user.email", "test@example.invalid"]);
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let base = corpus.refresh().unwrap();
    let add = |text: &str| Patch {
        edits: vec![Edit::Add { text: text.into() }],
    };
    let limits = PatchLimits {
        edits: 2,
        bytes: 1024,
    };
    let patch = add("a://1 :: part(part=1..) <=> b://1 :: part(part=1..)");
    let commit = corpus
        .commit_local(&base, &patch, limits, "discovery fixture")
        .unwrap()
        .unwrap();
    assert_eq!(repo.run(&["rev-parse", "HEAD"]).trim(), commit.as_str());
    assert_eq!(repo.run(&["rev-parse", "main^"]).trim(), head.as_str());
    assert!(repo.run(&["status", "--porcelain"]).is_empty());
    assert!(
        corpus
            .commit_local(&base, &patch, limits, "stale plan")
            .is_err()
    );
    let next = corpus.refresh().unwrap();
    assert_eq!(next.len(), 2);

    let other = repo.unrelated_commit();
    repo.run(&["checkout", "-b", "elsewhere", other.as_str()]);
    let published = corpus
        .commit_local(
            &next,
            &add("a://3 :: part(part=1..) <=> b://3 :: part(part=1..)"),
            limits,
            "discovery fixture",
        )
        .unwrap()
        .unwrap();
    assert_eq!(repo.git.head("refs/heads/main").unwrap(), published);
    assert_eq!(repo.git.head("refs/heads/elsewhere").unwrap(), other);
    assert_eq!(corpus.refresh().unwrap().len(), 3);
    assert!(!repo.path("manifest.toml").exists());
}

#[test]
fn oversized_logical_addition_splits_by_assertion_id_and_retries_idempotently() {
    let repo = Repository::example();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let base = repo.commit_and_refresh(&mut corpus).unwrap();
    let first = "a://large => b://one\n";
    let second = "a://large => b://two\n";
    let note = "a".repeat(72 * 1024);
    let patch = Patch {
        edits: [first, second]
            .map(|stmt| Edit::Add {
                text: format!("# {note}\n{stmt}"),
            })
            .into(),
    };
    let plan = patch.plan(&base).unwrap();
    assert_eq!(plan.files.len(), 2);
    assert_eq!(plan.records.len(), 2);
    for record in &plan.records {
        let version = record.after.as_ref().unwrap();
        let leaf = Path::new(&version.path)
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap();
        assert!(leaf.len() > 1);
        assert!(record.id.hex().starts_with(&leaf[1..]));
    }
    repo.apply(plan.files);
    let loaded = repo.commit_and_refresh(&mut corpus).unwrap();
    assert_eq!(loaded.changed_since(&base).count(), 2);
    assert!(patch.plan(&loaded).unwrap().files.is_empty());
}

#[test]
fn manifest_edits_revalidate_unchanged_assertions() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let initial = repo.commit();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let accepted = corpus.refresh().unwrap();
    repo.write("manifest.toml", MANIFEST.replace("b = ", "c = "));
    assert!(matches!(
        repo.commit_and_refresh(&mut corpus),
        Err(Error::Invalid(message)) if message.contains("unregistered shard namespace")
    ));
    assert_eq!(corpus.visible().unwrap().commit(), &initial);

    let extended = format!("{MANIFEST}c = {{}}\n");
    repo.write("manifest.toml", &extended);
    let valid = repo.commit_and_refresh(&mut corpus).unwrap();
    assert!(valid.manifest().namespaces.contains_key("c"));
    assert_eq!(valid.changed_since(&accepted).count(), 0);
    assert_eq!(valid.get(&id(A)).unwrap().text, A);

    repo.write(
        "manifest.toml",
        extended.replace("a = {}", "a = { references = { '[a-z]+' = {} } }"),
    );
    assert!(matches!(
        repo.commit_and_refresh(&mut corpus),
        Err(Error::Language { diagnostic, .. }) if diagnostic.message.contains("does not match")
    ));
    assert_eq!(corpus.visible().unwrap().commit(), valid.commit());
}

#[test]
fn indexes_every_operator_in_both_modes_and_rejects_non_relationship_drafts() {
    let repo = Repository::example();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let base = repo.commit_and_refresh(&mut corpus).unwrap();

    let retired = "absent a://1 in b scope=series, relation=eq\n";
    let patch = Patch {
        edits: vec![Edit::Add {
            text: retired.into(),
        }],
    };
    assert!(matches!(patch.plan(&base), Err(Error::Language { .. })));

    let mut records = Vec::new();
    for (i, operator) in ["<=>", "=>", "!<=>", "!=>"].into_iter().enumerate() {
        records.push(format!(
            "# Reviewed relationship\na://{i} {operator} b://{i}\n"
        ));
        records.push(format!(
            "# Reviewed relationship\na://{i}-group {operator} {{b://{i}-group}}\n"
        ));
    }
    let patch = Patch {
        edits: records
            .iter()
            .map(|text| Edit::Add { text: text.clone() })
            .collect(),
    };
    repo.apply(patch.plan(&base).unwrap().files);
    let accepted = repo.commit();
    let visible = corpus.refresh().unwrap();
    assert_eq!(visible.len(), records.len());
    for (i, operator) in ["<=>", "=>", "!<=>", "!=>"].into_iter().enumerate() {
        let positional = visible.get(&id(&records[2 * i])).unwrap();
        let collective = visible.get(&id(&records[2 * i + 1])).unwrap();
        assert_eq!(positional.evaluated().operator.as_str(), operator);
        assert_eq!(collective.evaluated().operator.as_str(), operator);
        assert!(matches!(
            positional.evaluated().alignment,
            trakkin_mappings_language::Alignment::Positional(_)
        ));
        assert!(matches!(
            collective.evaluated().alignment,
            trakkin_mappings_language::Alignment::Collective
        ));
    }

    repo.write(MOVED, retired);
    repo.commit();
    assert!(matches!(corpus.refresh(), Err(Error::Language { .. })));
    assert_eq!(corpus.visible().unwrap().commit(), &accepted);
}

#[test]
fn candidate_commit_cannot_be_published_without_the_configured_branch() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let accepted = repo.commit();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let initial = corpus.refresh().unwrap();

    repo.run(&["checkout", "-b", "candidate"]);
    let content = shard(&[A, B]);
    repo.write(SHARD, &content);
    let candidate = repo.commit();
    assert!(corpus.candidate(&candidate).unwrap().get(&id(B)).is_some());
    assert_eq!(corpus.refresh().unwrap().commit(), &accepted);
    assert!(corpus.historical(&candidate, SHARD, &id(B)).is_err());

    repo.run(&["checkout", "main"]);
    repo.run(&["merge", "--ff-only", "candidate"]);
    let accepted_candidate = corpus.refresh().unwrap();
    assert_eq!(accepted_candidate.commit(), &candidate);
    assert!(initial.get(&id(B)).is_none());

    let historical = corpus
        .historical(&candidate, SHARD, &id(B))
        .unwrap()
        .unwrap();
    let indexed = accepted_candidate.get(&id(B)).unwrap();
    assert_eq!(historical.text, B);
    assert_eq!(historical.text, indexed.text);
    assert_eq!(historical.path, indexed.path);
}

#[test]
fn shards_live_under_their_namespace_pair() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    repo.commit();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let valid = corpus.refresh().unwrap();
    for misplaced in ["mappings/a/12/3.trk", "mappings/b+a/12/3.trk"] {
        for folder in ["mappings/a+b", "mappings/a", "mappings/b+a"] {
            let _ = fs::remove_dir_all(repo.path(folder));
        }
        repo.write(misplaced, A);
        repo.commit();
        assert!(corpus.refresh().is_err(), "{misplaced}");
        assert_eq!(corpus.visible().unwrap().commit(), valid.commit());
    }
    let record = trakkin_mappings_language::parse(A)
        .unwrap()
        .into_records()
        .remove(0);
    let path = valid.manifest().shard_path(&record);
    assert!(path.starts_with("mappings/a+b/"), "{path}");
}

#[test]
fn shards_live_in_the_mappings_folder_unless_the_manifest_names_another_and_strays_are_rejected() {
    let repo = Repository::example();
    repo.write("mappings/a+b/12/3.trk", A);
    repo.write("README.md", "# Corpus\n");
    repo.write("docs/guide.md", "Guide\n");
    repo.commit();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let valid = corpus.refresh().unwrap();
    assert_eq!(valid.len(), 1);
    let record = parse(B).unwrap().into_records().remove(0);
    assert!(
        valid
            .manifest()
            .shard_path(&record)
            .starts_with("mappings/a+b/")
    );
    repo.write("README.md", "# Corpus, revised\n");
    repo.commit();
    assert_eq!(corpus.refresh().unwrap().len(), 1);
    for stray in [
        "mappings/a+bb/12/3.trk",
        "notes.trk",
        "a+b/12/3.trk",
        "docs/12/3.trk",
        "mappings/b+a/12/3.trk",
        "mappings/a+b/notes.md",
    ] {
        repo.write(stray, B);
        repo.commit();
        assert!(corpus.refresh().is_err(), "{stray}");
        fs::remove_file(repo.path(stray)).unwrap();
        repo.commit();
        corpus.refresh().unwrap();
    }

    repo.write(
        "manifest.toml",
        MANIFEST.replace("licenses", "shards = \"data/mappings\"\nlicenses"),
    );
    fs::create_dir_all(repo.path("data/mappings")).unwrap();
    repo.run(&["mv", "mappings/a+b", "data/mappings/a+b"]);
    repo.commit();
    let nested = corpus.refresh().unwrap();
    assert_eq!(nested.len(), 1);
    assert!(
        nested
            .manifest()
            .shard_path(&record)
            .starts_with("data/mappings/a+b/")
    );
    repo.write(
        "manifest.toml",
        MANIFEST.replace("licenses", "shards = \".\"\nlicenses"),
    );
    let _ = fs::remove_dir_all(repo.path("a+b"));
    repo.run(&["mv", "data/mappings/a+b", "a+b"]);
    repo.commit();
    let root = corpus.refresh().unwrap();
    assert_eq!(root.len(), 1);
    assert!(root.manifest().shard_path(&record).starts_with("a+b/"));
    for invalid in [
        "",
        "/data",
        "../data",
        "data/../x",
        ".git",
        "manifest.toml/x",
    ] {
        repo.write(
            "manifest.toml",
            MANIFEST.replace("licenses", &format!("shards = {invalid:?}\nlicenses")),
        );
        repo.commit();
        assert!(corpus.refresh().is_err(), "{invalid:?}");
    }
}

#[test]
fn keys_from_a_newer_manifest_stop_maintainers_but_not_readers() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    repo.write("manifest.toml", format!("homepage = 'later'\n{MANIFEST}"));
    let commit = repo.commit();
    assert_eq!(
        read_changes(&repo.git, None, &commit),
        (false, [id(A)].into(), BTreeSet::new())
    );
    let error = Corpus::local(repo.git.clone(), "refs/heads/main", "example")
        .unwrap()
        .refresh()
        .err()
        .unwrap();
    assert!(error.to_string().contains("homepage"), "{error}");
}

fn read_changes(
    git: &GitRepository,
    base: Option<&Commit>,
    target: &Commit,
) -> (bool, BTreeSet<Digest>, BTreeSet<Digest>) {
    let mut changes = Changes::between(git.clone(), base, target).unwrap();
    let (mut changed, mut removed) = (BTreeSet::new(), BTreeSet::new());
    while let Some(batch) = changes.next_batch().unwrap() {
        for shard in batch {
            changed.extend(
                shard
                    .changed
                    .iter()
                    .map(|evaluated| evaluated.assertion.record.assertion_id()),
            );
            removed.extend(shard.removed);
        }
    }
    (changes.base().is_some(), changed, removed)
}

#[test]
fn changes_read_only_what_differs_and_otherwise_the_whole_revision() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let first = repo.commit();
    let unrelated = repo.unrelated_commit();
    assert_eq!(
        read_changes(&repo.git, None, &first),
        (false, [id(A)].into(), BTreeSet::new())
    );

    repo.write(MOVED, B);
    let added = repo.commit();
    assert_eq!(
        read_changes(&repo.git, Some(&first), &added),
        (true, [id(B)].into(), BTreeSet::new())
    );

    repo.write(MOVED, format!("# Reviewed\n{B}"));
    let annotated = repo.commit();
    assert_eq!(
        read_changes(&repo.git, Some(&added), &annotated),
        (true, [id(B)].into(), BTreeSet::new())
    );

    fs::remove_file(repo.path(SHARD)).unwrap();
    let removed = repo.commit();
    assert_eq!(
        read_changes(&repo.git, Some(&annotated), &removed),
        (true, BTreeSet::new(), [id(A)].into())
    );

    repo.write("manifest.toml", format!("{MANIFEST}c = {{}}\n"));
    let manifest = repo.commit();
    let whole = (false, [id(B)].into(), BTreeSet::new());
    assert_eq!(read_changes(&repo.git, Some(&removed), &manifest), whole);
    assert_eq!(read_changes(&repo.git, Some(&unrelated), &manifest), whole);
    let missing: Commit = "0".repeat(40).parse().unwrap();
    assert_eq!(read_changes(&repo.git, Some(&missing), &manifest), whole);

    repo.write("a+c/12/3.trk", "a://1 <=> c://1\n");
    repo.write("a+d/12/3.trk", "a://1 <=> d://1\n");
    let unregistered = repo.commit();
    assert!(Changes::between(repo.git.clone(), Some(&manifest), &unregistered).is_err());
}
