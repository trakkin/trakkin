mod corpus;
mod error;
mod git;
mod layout;
mod location;
mod manifest;
mod patch;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;

pub use corpus::{Assertion, Candidate, Changes, Corpus, Evaluated, ShardChange, Snapshot};
pub use corpus::{CompactEdits, CompactRevision, MetadataEdit, indexed_references};
pub use error::{Error, Result};
pub use git::{Commit, GitRepository, GitTransport, RemoteBranch};
pub use layout::SHARD_LIMITS;
pub use location::{Location, cache_directory};
pub use manifest::{Agreement, Manifest, NamespaceDefinition, Pattern, ReferenceRule, Selectors};
pub use patch::{Edit, FileChange, Patch, PatchLimits, Plan, RecordChange, RecordVersion};

pub const DISCOVERED: &str = "discovered";
