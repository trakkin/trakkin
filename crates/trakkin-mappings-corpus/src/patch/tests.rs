use std::{fs, path::Path};

use super::*;
use crate::{
    corpus::tests::{A, B, MOVED, SHARD, id, shard},
    testing::Repository,
};

#[test]
fn patch_rebases_by_revision_after_relocation_and_preserves_other_records() {
    let repo = Repository::example();
    repo.write(SHARD, A);
    repo.commit();
    let mut corpus = repo.corpus();
    let base = corpus.refresh().unwrap();
    let expected = base.get(&id(A)).unwrap().record.revision().clone();
    fs::remove_file(repo.path(SHARD)).unwrap();
    repo.write(MOVED, shard(&[A, B]));
    repo.commit();
    let current = corpus.refresh().unwrap();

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
        change.before.as_ref().unwrap().revision,
        change.after.as_ref().unwrap().revision
    );
    repo.apply(plan.files);
    repo.commit();
    let updated = corpus.refresh().unwrap();
    assert_eq!(updated.get(&id(B)).unwrap().text, B);
    assert_eq!(
        updated.get(&id(A)).unwrap().evaluated(),
        current.get(&id(A)).unwrap().evaluated()
    );
    assert!(matches!(patch.plan(&updated), Err(Error::Conflict(_))));
}

#[test]
fn oversized_logical_addition_splits_by_assertion_id_and_retries_idempotently() {
    let repo = Repository::example();
    let mut corpus = repo.corpus();
    repo.commit();
    let base = corpus.refresh().unwrap();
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
    repo.commit();
    let loaded = corpus.refresh().unwrap();
    assert_eq!(loaded.changed_since(&base).count(), 2);
    assert!(patch.plan(&loaded).unwrap().files.is_empty());
}
