use std::{io, process::ExitStatus};

use trakkin_mappings_language::Diagnostic;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("Git: {0}")]
    Git(String),
    #[error("Git could not fetch branch {branch} ({status})")]
    Fetch { branch: String, status: ExitStatus },
    #[error("invalid corpus: {0}")]
    Invalid(String),
    #[error("{path}: {diagnostic}")]
    Language {
        path: String,
        diagnostic: Diagnostic,
    },
    #[error("corpus resource limit exceeded: {0}")]
    Limit(&'static str),
    #[error("corpus requires explicit rebuild: {0}")]
    Rebuild(&'static str),
    #[error("logical patch conflict: {0}")]
    Conflict(String),
    #[error("corpus configuration: {0}")]
    Config(String),
}

impl Error {
    pub(crate) fn in_file(path: &str) -> impl Fn(Diagnostic) -> Self {
        move |diagnostic| Self::Language {
            path: path.into(),
            diagnostic,
        }
    }
}
