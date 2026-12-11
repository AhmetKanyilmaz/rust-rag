//! Integration coverage for the reusable embedding runtime.
//!
//! These tests never download or load model weights: they exercise cache
//! invalidation and error containment on a cache directory without a model.

use std::fs;
use std::path::PathBuf;

use rust_rag_retrieval::{EmbeddingRuntime, LocalEmbeddingModel, RetrievalError};

struct EmptyCache(PathBuf);

impl EmptyCache {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "rust-rag-runtime-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_nanos())
        ));
        fs::create_dir_all(&path).expect("runtime test directory should be created");
        Self(path)
    }
}

impl Drop for EmptyCache {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn failed_model_load_leaves_no_cached_model_behind() {
    let cache = EmptyCache::new();
    let runtime = EmbeddingRuntime::new();

    // A missing model must fail without poisoning or populating the cache, so a
    // later attempt after the user downloads the model starts from a clean state.
    for _ in 0..2 {
        let error = runtime
            .acquire(LocalEmbeddingModel::MultilingualE5Small, &cache.0, 8)
            .err()
            .expect("a model that is not downloaded must not load");
        assert!(matches!(error, RetrievalError::MissingModelFiles { .. }));
        assert!(!runtime.is_loaded());
    }
    assert_eq!(runtime.initialization_count(), 0);
    assert_eq!(runtime.cached_uses(), 0);
    assert!(!runtime.release());
}

#[test]
fn lease_requests_reject_an_invalid_batch_size_before_touching_the_model() {
    let cache = EmptyCache::new();
    let runtime = EmbeddingRuntime::new();

    let error = runtime
        .acquire(LocalEmbeddingModel::MultilingualE5Small, &cache.0, 0)
        .err()
        .expect("zero batch size must be rejected");
    assert!(matches!(error, RetrievalError::InvalidInput(_)));
    assert!(!runtime.is_loaded());
    assert_eq!(runtime.initialization_count(), 0);
}
