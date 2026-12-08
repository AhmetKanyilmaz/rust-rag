use std::fmt;
use std::io;

#[derive(Debug)]
pub enum RetrievalError {
    Io(io::Error),
    Sqlite(rusqlite::Error),
    Network(reqwest::Error),
    FastEmbed(String),
    UnsupportedModel(String),
    MissingModelFiles { model: String, files: Vec<String> },
    IncompatibleEmbeddingModel { stored: String, requested: String },
    IncompatibleEmbeddingDimension { stored: usize, requested: usize },
    InvalidEmbedding { expected: usize, actual: usize },
    InvalidEmbeddingCount { expected: usize, actual: usize },
    InvalidInput(&'static str),
    Cancelled,
    NoEmbeddingModelConfigured,
}

impl fmt::Display for RetrievalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "filesystem operation failed: {error}"),
            Self::Sqlite(error) => write!(formatter, "local index database error: {error}"),
            Self::Network(error) => write!(formatter, "model download failed: {error}"),
            Self::FastEmbed(error) => write!(formatter, "could not initialize local embedding model: {error}"),
            Self::UnsupportedModel(model) => write!(
                formatter,
                "unsupported embedding model '{model}'; use multilingual-e5-small or bge-m3"
            ),
            Self::MissingModelFiles { model, files } => write!(
                formatter,
                "model '{model}' is not fully downloaded; missing {}. Run `rust-rag models download {model}`",
                files.join(", ")
            ),
            Self::IncompatibleEmbeddingModel { stored, requested } => write!(
                formatter,
                "index uses embedding model '{stored}', but '{requested}' was requested; delete and rebuild the index to change models"
            ),
            Self::IncompatibleEmbeddingDimension { stored, requested } => write!(
                formatter,
                "index embedding dimension is {stored}, but the provider returned {requested}; delete and rebuild the index"
            ),
            Self::InvalidEmbedding { expected, actual } => write!(
                formatter,
                "embedding has {actual} dimensions; expected {expected}"
            ),
            Self::InvalidEmbeddingCount { expected, actual } => write!(
                formatter,
                "embedding provider returned {actual} vectors; expected {expected}"
            ),
            Self::InvalidInput(reason) => formatter.write_str(reason),
            Self::Cancelled => formatter.write_str("model download was cancelled"),
            Self::NoEmbeddingModelConfigured => formatter.write_str(
                "the local index has no embedding model configured; index a document before searching",
            ),
        }
    }
}

impl std::error::Error for RetrievalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Sqlite(error) => Some(error),
            Self::Network(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for RetrievalError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for RetrievalError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<reqwest::Error> for RetrievalError {
    fn from(error: reqwest::Error) -> Self {
        Self::Network(error)
    }
}
