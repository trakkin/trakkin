#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("Git: {0}")]
    Git(String),
    #[error("Git could not fetch branch {branch} ({status})")]
    Fetch {
        branch: String,
        status: std::process::ExitStatus,
    },
    #[error("invalid corpus: {0}")]
    Invalid(String),
    #[error("{path}: {diagnostic}")]
    Language {
        path: String,
        diagnostic: trakkin_mappings_language::Diagnostic,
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

pub type Result<T> = std::result::Result<T, Error>;
