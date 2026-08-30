use std::collections::BTreeMap;

use crate::{Digest, Record, domain_digest};

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum DuplicateAssertion {
    #[error("duplicate assertion: {0}")]
    Duplicate(Digest),
    #[error("distinct canonical statements have the same digest: {0}")]
    Collision(Digest),
}

pub fn check_unique_assertions<'a>(
    records: impl IntoIterator<Item = &'a Record>,
) -> Result<(), DuplicateAssertion> {
    let mut seen = BTreeMap::new();
    for record in records {
        let canonical = record.canonical_statement();
        let id = domain_digest("trakkin:assertion:v1", canonical.as_bytes());
        match seen.entry(id) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(canonical);
            }
            std::collections::btree_map::Entry::Occupied(entry) => {
                if entry.get() == &canonical {
                    return Err(DuplicateAssertion::Duplicate(entry.key().clone()));
                }
                return Err(DuplicateAssertion::Collision(entry.key().clone()));
            }
        }
    }
    Ok(())
}
