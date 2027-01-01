use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    thread::{self, JoinHandle},
};

use trakkin_mappings_language::parse;

use super::*;
use crate::{
    Edit, FileChange, Patch, PatchLimits,
    testing::{MANIFEST, Repository},
};

pub(crate) const A: &str = "a://1 <=> b://1\n";
pub(crate) const B: &str = "a://2 => b://2\n";
pub(crate) const SHARD: &str = "mappings/a+b/12/3.trk";
pub(crate) const MOVED: &str = "mappings/a+b/ab/c.trk";

struct DumbGitServer {
    address: SocketAddr,
    worker: Option<JoinHandle<()>>,
}

impl Repository {
    pub(crate) fn corpus(&self) -> Corpus {
        Corpus::local(self.git.clone(), "refs/heads/main", "example").unwrap()
    }

    pub(crate) fn apply(&self, changes: Vec<FileChange>) {
        for FileChange { path, content } in changes {
            if let Some(bytes) = content {
                self.write(&path, bytes);
            } else if self.path(&path).exists() {
                fs::remove_file(self.path(&path)).unwrap();
            }
        }
    }

    fn unrelated_commit(&self) -> Commit {
        let tree = self.run(&["mktree"]);
        let commit = self.run(&["commit-tree", tree.trim(), "-m", "unrelated"]);
        commit.trim().parse().unwrap()
    }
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

pub(crate) fn id(text: &str) -> Digest {
    parse(text).unwrap().records()[0].assertion_id()
}

pub(crate) fn shard(records: &[&str]) -> String {
    let mut records = records.to_vec();
    records.sort_unstable_by_key(|text| id(text));
    records.join("\n")
}

fn read_changes(
    git: &GitRepository,
    base: Option<&Commit>,
    target: &Commit,
) -> (bool, BTreeMap<String, Vec<String>>) {
    let mut changes = Changes::between(git.clone(), base, target).unwrap();
    let mut shards = BTreeMap::new();
    while let Some(batch) = changes.next_batch().unwrap() {
        for shard in batch {
            shards.insert(
                shard.path,
                shard.records.into_iter().map(|(_, r)| r.format()).collect(),
            );
        }
    }
    (changes.base().is_some(), shards)
}

#[test]
fn delta_relocation_history_and_failed_refresh_are_atomic() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let first = repo.commit();
    assert_eq!(repo.git.head("refs/heads/main").unwrap(), first);
    let mut corpus = repo.corpus();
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
    let rebuilt = repo.corpus().refresh().unwrap();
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
fn candidate_checks_the_combined_tree_and_invalid_modes() {
    let repo = Repository::example();
    repo.commit();
    let mut corpus = repo.corpus();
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
fn manifest_edits_revalidate_unchanged_assertions() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let initial = repo.commit();
    let mut corpus = repo.corpus();
    let accepted = corpus.refresh().unwrap();
    repo.write("manifest.toml", MANIFEST.replace("b = ", "c = "));
    repo.commit();
    assert!(matches!(
        corpus.refresh(),
        Err(Error::Invalid(message)) if message.contains("unregistered shard namespace")
    ));
    assert_eq!(corpus.visible().unwrap().commit(), &initial);

    let extended = format!("{MANIFEST}c = {{}}\n");
    repo.write("manifest.toml", &extended);
    repo.commit();
    let valid = corpus.refresh().unwrap();
    assert!(valid.manifest().namespaces.contains_key("c"));
    assert_eq!(valid.changed_since(&accepted).count(), 0);
    assert_eq!(valid.get(&id(A)).unwrap().text, A);

    repo.write(
        "manifest.toml",
        extended.replace("a = {}", "a = { references = { '[a-z]+' = {} } }"),
    );
    repo.commit();
    assert!(matches!(
        corpus.refresh(),
        Err(Error::Language { diagnostic, .. }) if diagnostic.message.contains("does not match")
    ));
    assert_eq!(corpus.visible().unwrap().commit(), valid.commit());
}

#[test]
fn candidate_commit_cannot_be_published_without_the_configured_branch() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let accepted = repo.commit();
    let mut corpus = repo.corpus();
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
fn bulk_write_follows_the_checkout_and_refuses_a_stale_base() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let head = repo.commit();
    repo.run(&["config", "user.name", "Corpus Test"]);
    repo.run(&["config", "user.email", "test@example.invalid"]);
    let mut corpus = repo.corpus();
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
fn a_manifest_can_move_the_shards_to_another_folder() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    repo.write("README.md", "# Corpus\n");
    repo.commit();
    let mut corpus = repo.corpus();
    let original = corpus.refresh().unwrap();
    repo.write("notes.trk", B);
    repo.commit();
    assert!(corpus.refresh().is_err());

    fs::remove_file(repo.path("notes.trk")).unwrap();
    repo.write(
        "manifest.toml",
        MANIFEST.replace("licenses", "shards = \"data/mappings\"\nlicenses"),
    );
    fs::create_dir(repo.path("data")).unwrap();
    repo.run(&["mv", "mappings", "data/mappings"]);
    repo.commit();
    let moved = corpus.refresh().unwrap();
    assert_eq!(moved.len(), original.len());
    let record = parse(B).unwrap().into_records().remove(0);
    for (snapshot, folder) in [(original, "mappings/a+b/"), (moved, "data/mappings/a+b/")] {
        let path = snapshot.manifest().shard_path(&record);
        assert!(path.starts_with(folder), "{path}");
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
        (false, [(SHARD.into(), vec![A.into()])].into())
    );
    let error = repo.corpus().refresh().err().unwrap();
    assert!(error.to_string().contains("homepage"), "{error}");
}

#[test]
fn changes_read_only_what_differs_and_otherwise_the_whole_revision() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let first = repo.commit();
    let unrelated = repo.unrelated_commit();
    assert_eq!(
        read_changes(&repo.git, None, &first),
        (false, [(SHARD.into(), vec![A.into()])].into())
    );

    repo.write(MOVED, B);
    let added = repo.commit();
    assert_eq!(
        read_changes(&repo.git, Some(&first), &added),
        (true, [(MOVED.into(), vec![B.into()])].into())
    );

    let reviewed = format!("# Reviewed\n{B}");
    repo.write(MOVED, &reviewed);
    let annotated = repo.commit();
    assert_eq!(
        read_changes(&repo.git, Some(&added), &annotated),
        (true, [(MOVED.into(), vec![reviewed.clone()])].into())
    );

    fs::remove_file(repo.path(SHARD)).unwrap();
    let removed = repo.commit();
    assert_eq!(
        read_changes(&repo.git, Some(&annotated), &removed),
        (true, [(SHARD.into(), vec![])].into())
    );

    repo.write("manifest.toml", format!("{MANIFEST}c = {{}}\n"));
    let manifest = repo.commit();
    let whole = (false, [(MOVED.into(), vec![reviewed])].into());
    assert_eq!(read_changes(&repo.git, Some(&removed), &manifest), whole);
    assert_eq!(read_changes(&repo.git, Some(&unrelated), &manifest), whole);
    let missing: Commit = "0".repeat(40).parse().unwrap();
    assert_eq!(read_changes(&repo.git, Some(&missing), &manifest), whole);

    repo.write("a+c/12/3.trk", "a://1 <=> c://1\n");
    repo.write("a+d/12/3.trk", "a://1 <=> d://1\n");
    let unregistered = repo.commit();
    assert!(Changes::between(repo.git.clone(), Some(&manifest), &unregistered).is_err());
}

#[test]
fn shortened_postings_agree_with_exhaustive_contradiction_checks() {
    let manifest = Manifest::parse(
        b"version=1\ninstance='test'\nlicenses=['CC0-1.0']\n[namespaces]\na={}\nb={}\n",
    )
    .unwrap();
    let positive = [
        "a://1 => b://1\n",
        "a://1 <=> b://1\n",
        "b://1 => a://1\n",
        "{a://1, a://2} <=> {b://1}\n",
        "a://1 @2 <=> [b://1, b://2]\n",
        "a://2 => b://1\n",
    ];
    let negative = [
        "a://1 !=> b://1\n",
        "b://1 !<=> a://1\n",
        "a://1 !=> b://2\n",
        "{b://1} !<=> {a://1, a://2}\n",
        "[b://1, b://2] !<=> a://1 @2\n",
        "b://1 !=> a://2\n",
    ];
    for first in positive {
        for second in negative {
            let second = format!("# Reason for denial\n{second}");
            for (left, right) in [(first, second.as_str()), (second.as_str(), first)] {
                let mut snapshot =
                    Snapshot::empty("1".repeat(40).parse().unwrap(), manifest.clone());
                let mut insert = |text: &str| {
                    let record = parse_record(text, SHARD_LIMITS).unwrap();
                    let shard = Arc::new(Shard {
                        path: "fixture".into(),
                        text: text.into(),
                    });
                    snapshot.insert(&shard, Row::new(record.assertion_id(), &record))
                };
                let meaning = |text: &str| {
                    let record = parse_record(text, SHARD_LIMITS).unwrap();
                    evaluate(&record, &mut EvaluationBudget::default()).unwrap()
                };
                let expected = contradicts(&meaning(left), &meaning(right));
                insert(left).unwrap();
                assert_eq!(insert(right).is_err(), expected);
            }
        }
    }
}
