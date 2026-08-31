use std::{fs, sync::Arc};

use trakkin_mappings_language::{Digest, parse};

use crate::{
    Corpus, Error, Snapshot,
    testing::{MANIFEST, Repository},
};

const A: &str = "a://1 <=> b://1\n";
const B: &str = "a://2 => b://2\n";
const SHARD: &str = "mappings/a+b/12/3.trk";
const MOVED: &str = "mappings/a+b/ab/c.trk";

impl Repository {
    fn commit_and_refresh(&self, corpus: &mut Corpus) -> crate::Result<Arc<Snapshot>> {
        self.commit();
        corpus.refresh()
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
fn relocation_and_failed_refresh_are_atomic() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let first = repo.commit();
    assert_eq!(repo.git.head("refs/heads/main").unwrap(), first);
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    let base = corpus.refresh().unwrap();
    assert_eq!(
        base.by_reference(&"b://1".parse().unwrap(), None, 10)
            .count(),
        1
    );

    fs::remove_file(repo.path(SHARD)).unwrap();
    repo.write(MOVED, shard(&[A, B]));
    let next = repo.commit();
    let indexed = corpus.refresh().unwrap();
    let list = |current: &Snapshot| {
        current
            .assertions(None, 10)
            .map(|(id, row)| (id.clone(), row.text, row.path))
            .collect::<Vec<_>>()
    };
    let referring = indexed
        .by_reference(&"b://1".parse().unwrap(), None, 10)
        .map(|(id, row)| (id.clone(), row.path))
        .collect::<Vec<_>>();
    assert_eq!(referring, [(id(A), MOVED.to_owned())]);
    assert_eq!(list(&corpus.visible().unwrap()), list(&indexed));
    assert_eq!(base.get(&id(A)).unwrap().path, SHARD);
    assert_eq!(indexed.get(&id(A)).unwrap().path, MOVED);

    repo.write(SHARD, A);
    repo.commit();
    assert!(corpus.refresh().is_err());
    assert_eq!(corpus.visible().unwrap().commit(), &next);
    assert!(
        Corpus::local(repo.git, "refs/heads/main", "different")
            .unwrap()
            .refresh()
            .is_err()
    );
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
fn refresh_rejects_submodules() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    let accepted = repo.commit();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    corpus.refresh().unwrap();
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
fn indexes_every_operator_in_both_modes() {
    let repo = Repository::example();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();

    let mut records = Vec::new();
    for (i, operator) in ["<=>", "=>", "!<=>", "!=>"].into_iter().enumerate() {
        records.push(format!(
            "# Reviewed relationship\na://{i} {operator} b://{i}\n"
        ));
        records.push(format!(
            "# Reviewed relationship\na://{i}-group {operator} {{b://{i}-group}}\n"
        ));
    }
    repo.write(
        SHARD,
        shard(&records.iter().map(String::as_str).collect::<Vec<_>>()),
    );
    repo.commit();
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
}

#[test]
fn shards_live_in_the_mappings_folder_unless_the_manifest_names_another_and_strays_are_rejected() {
    let repo = Repository::example();
    repo.write("mappings/a+b/12/3.trk", A);
    repo.write("README.md", "# Corpus\n");
    repo.write("docs/guide.md", "Guide\n");
    repo.commit();
    let mut corpus = Corpus::local(repo.git.clone(), "refs/heads/main", "example").unwrap();
    assert_eq!(corpus.refresh().unwrap().len(), 1);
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
    assert_eq!(corpus.refresh().unwrap().len(), 1);
    repo.write(
        "manifest.toml",
        MANIFEST.replace("licenses", "shards = \".\"\nlicenses"),
    );
    let _ = fs::remove_dir_all(repo.path("a+b"));
    repo.run(&["mv", "data/mappings/a+b", "a+b"]);
    repo.commit();
    assert_eq!(corpus.refresh().unwrap().len(), 1);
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
