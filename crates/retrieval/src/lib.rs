//! Local embedding, persistent indexing, and hybrid retrieval for rust-rag.

mod embedding;
mod error;
mod models;
mod store;

pub use embedding::{EmbeddingProvider, FastEmbedProvider, InputKind};
pub use error::RetrievalError;
pub use models::{
    EmbeddingModelDescriptor, LocalEmbeddingModel, download_model, embedding_models,
    model_is_downloaded,
};
pub use store::{
    IndexOutcome, IndexedDocument, IndexingOptions, SearchFilter, SearchOptions, SearchResult,
    Store,
};
