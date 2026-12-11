//! Local embedding, persistent indexing, and hybrid retrieval for rust-rag.

mod embedding;
mod error;
mod models;
mod runtime;
mod store;

pub use embedding::{EmbeddingProvider, FastEmbedProvider, InputKind};
pub use error::RetrievalError;
pub use models::{
    EmbeddingModelDescriptor, LocalEmbeddingModel, ModelDownloadProgress, delete_model_cache,
    download_model, download_model_with_progress, embedding_models, model_has_integrity_manifest,
    model_is_downloaded, verify_model_integrity,
};
pub use runtime::{DEFAULT_IDLE_RELEASE, EmbeddingLease, EmbeddingRuntime};
pub use store::{
    ConversationHistory, ConversationSummary, DEFAULT_WORKSPACE_ID, DocumentChunkPreview,
    DocumentListOptions, IndexOutcome, IndexedDocument, IndexingOptions, SearchFilter,
    SearchOptions, SearchResult, Store, StoredMessage, Workspace, WorkspaceDocument,
};
