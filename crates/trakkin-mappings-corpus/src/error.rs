#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("Git: {0}")]
    Git(String),
    #[error("invalid corpus: {0}")]
    Invalid(String),
    #[error("{path}: {diagnostic}")]
    Language {
        path: String,
        diagnostic: trakkin_mappings_language::Diagnostic,
    },
    #[error("corpus resource limit exceeded: {0}")]
    Limit(&'static str),
}

pub type Result<T> = std::result::Result<T, Error>;
