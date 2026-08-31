mod corpus;
mod error;
mod git;
mod layout;
mod manifest;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;

pub use corpus::{Assertion, Corpus, Snapshot};
pub use error::{Error, Result};
pub use git::{Commit, GitRepository};
pub use layout::SHARD_LIMITS;
pub use manifest::{Agreement, Manifest, NamespaceDefinition, Pattern, ReferenceRule, Selectors};
